# NIO Mate Phase 2 Tauri v2 POC — Core (`nio-mate-tauri-poc`)

Minimal but real Tauri v2 macOS app for the Phase 2 POC core:

1. **Login / cookie subsystem** — two fixed isolated `WKWebsiteDataStore` profiles (account A and B),
   `login-a` / `login-b` windows loading `https://www.nio.cn/`, interactive (visible, 5 min) and
   hidden renewal (hidden, 30 s deadline, 8 s settle) modes, navigation guard, popup/download/permission
   denial, 250 ms `WKHTTPCookieStore.getAllCookies` polling, Rust port of `parseWebLogin`, single-store
   clear, and `nio-account-info` cookie injection (real-site `access_token` cookie shape; Electron `seedSiteCookie` used `token`).
2. **Synthetic automated test harness** — a loopback HTTP server (127.0.0.1:17659 or fallback) with
   test pages and `POC_AUTOTEST=<mode>` CLI modes that need no NIO credentials.
3. **Origin prototype** — main window at `http://127.0.0.1:<bound port>/` (control UI + interactive
   login harness) and a `tauri://localhost` custom-protocol comparison window.
4. **Tray icon + pop-up panel** — macOS template tray icon, left-click toggle with the 350 ms
   debounce, right-click Show/Hide + Quit menu, `panel` window (342×470, transparent, always on
   top) at `http://127.0.0.1:<port>/panel.html`, `NSPopUpMenuWindowLevel` (101) +
   `CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle`, `window-vibrancy` Popover material,
   work-area placement, blur-hide, and the `POC_AUTOTEST=tray` mode (see §11 and `notes/build-tray.md`).

Not implemented here (intentionally): automatic cross-day renewal scheduler (only manual
`Renew A/B (hidden)` exists), account rotation transaction, native login gateway / Black-Box
acquisition, session file encryption, the full Electron tray menu (7 items) and panel
actions/`resize` IPC. Those belong to the next phase. See `REPORT.md` §2 for the full scope list.

Verified on: macOS 27.0 (26A428), arm64, WebKit 22625.1.29.11.27 / Safari 27.0, `tauri 2.13.1`,
`wry 0.58.2`, `objc2 0.6.5`, `block2 0.6.2`. Current binaries were built with Rust 1.100.1
(`Cargo.toml` sets `rust-version = "1.95"`; an earlier round built with 1.95.0). No Tauri CLI is required.

---

## 1. Prerequisites

- macOS **14.0 or newer** (required by `WKWebsiteDataStore.dataStoreForIdentifier:`;
  `tauri.conf.json` sets `bundle.macOS.minimumSystemVersion: "14.0"`, and the app refuses to open
  login windows below macOS 14 because wry would silently fall back to the shared default store).
- Rust toolchain (`Cargo.toml` `rust-version = "1.95"`; built here with 1.100.1; `tauri 2.13.1` requires MSRV 1.92).
- Network access to crates.io for the first build. No Node.js, no Tauri CLI, no Xcode project.
- For `POC_AUTOTEST=nio-probe` and interactive real login: network access to `https://www.nio.cn/`.

Dependencies (pinned in `Cargo.toml` / `Cargo.lock`): `tauri 2.13.1`, `tauri-build 2.8.1`,
`serde 1`, `serde_json 1`, `objc2 0.6.5`, `block2 0.6.2`, `objc2-foundation 0.3.2`,
`objc2-web-kit 0.3.2`. No other crates.

---

## 2. Layout

```
poc/tauri-poc/
├── Cargo.toml / Cargo.lock        # package nio-mate-tauri-poc
├── build.rs                       # AppManifest::commands([...]) -> allow-* permissions
├── tauri.conf.json                # identifier local.niomate.tauri-poc, frontendDist ./dist
├── capabilities/
│   ├── app.json                   # windows ["main","panel"], remote http://127.0.0.1:*, local:false
│   └── local-custom.json          # window ["custom"], local:true (origin-custom test only)
├── permissions/default.toml       # app permission set referenced by the capabilities above
├── dist/                          # embedded custom-protocol assets (custom.html, custom-data.json)
├── icons/                         # RGBA PNGs required by generate_context!
├── src/
│   ├── main.rs                    # app wiring, window-event routing, autotest dispatch
│   ├── parse_web_login.rs         # Rust port of parseWebLogin + readLogin + seedSiteCookie helpers
│   ├── cookie.rs                  # WKWebsiteDataStore / WKHTTPCookieStore (objc2), clear/inject
│   ├── login.rs                   # login window builder, nav guard, polling controller, timers
│   ├── webview_util.rs            # native-side evaluateJavaScript / async probes + WKWebView config probe
│   ├── capability.rs              # config-derived capability checks (embeds capabilities/*.json)
│   ├── state.rs                   # shared state, login outcomes, redaction, config-derived status snapshot
│   ├── commands.rs                # Tauri commands + main/custom window builders
│   ├── server.rs                  # loopback HTTP server + synthetic test pages + /panel.html + /api/panel
│   ├── control_ui.html            # control UI / interactive login harness served at /
│   ├── tray.rs                    # tray icon, panel window, NSWindow/vibrancy, placement, debounce
│   ├── panel.html                 # tray panel UI served at /panel.html
│   ├── account.rs                 # partition selection rules + token redaction
│   ├── util.rs                    # ISO-8601 UTC, macOS version, arch
│   └── autotest.rs                # POC_AUTOTEST modes
├── scripts/run-autotests.sh       # build + cargo test + all autotests -> evidence/
├── scripts/crop-tray-screenshots.sh # reproduce evidence/*-crop.png from full-screen captures (sips)
├── scripts/summarize-evidence.py  # rebuild evidence/autotest-summary.txt from latest evidence files
├── evidence/                      # latest per-mode JSON/logs; results.json = verification baseline;
│                                  # verification/ = refreshed logs, exit codes, command indexes, release smoke
├── notes/                         # tauri-api.md, desktop-spec.md (inputs), build-core.md, build-tray.md, sidecar-budget.md
└── README.md
```

---

## 3. Build and run

```bash
cd /Users/kale/NIO-Mate-poc/poc/tauri-poc

# debug build (no Tauri CLI needed)
cargo build

# unit tests (35 passed / 0 failed; includes all 26 frozen parseWebLogin vectors from
# repo-root fixtures/session/vectors.json and login::tests::hold_open_gate_only_visible_interactive_and_env_one)
cargo test

# production-like build (custom protocol enabled, tauri::is_dev() == false)
cargo build --release --features custom-protocol
```

Current build outputs (round 4; mtime 2026-12-24T21:13:40Z / 21:13:55Z = 2026-12-25 05:13 local):
`target/debug/nio-mate-tauri-poc` = **33,378,512 bytes**; `target/release/nio-mate-tauri-poc` =
**13,977,328 bytes**. Full build logs are saved: `evidence/cargo-build.log` (`Finished dev profile ... in 5.32s`)
and `evidence/cargo-release-build.log` (`Finished release profile ... in 14.66s`); `cargo test` →
35 passed (`evidence/cargo-test.log`). `evidence/verification/logs/environment.log` refreshed `2026-12-25T03:09:36Z`.

Plain `cargo` produces a bare executable (no `.app` bundle / signing / Info.plist); run the binary
directly:

```bash
# interactive mode: starts the loopback server (17659 preferred, random port if busy) and opens
# the visible main window at http://127.0.0.1:<bound port>/ (control UI + login harness)
./target/debug/nio-mate-tauri-poc
```

`POC_FORCE_PORT_FALLBACK=1` forces an OS-assigned port even if 17659 is free.

---

## 4. Data stores and fixed identifiers

| Store | UUID (frozen) | Derived as |
|---|---|---|
| A (account) | `79792360-8720-5926-ae16-02009e82ee7a` | UUIDv5(NAMESPACE_DNS, `nio-mate.account`) |
| B (alternate) | `2b95be6d-e324-5849-a95d-f0608c4c837b` | UUIDv5(NAMESPACE_DNS, `nio-mate.alternate`) |

Applied with `WebviewWindowBuilder::profile_identifier([u8; 16])` (the non-deprecated form of
`data_store_identifier`; wry calls `WKWebsiteDataStore.dataStoreForIdentifier:`). Persistence lives
under `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<uuid>/` for the unbundled binary.

---

## 5. Capabilities, IPC and the no-IPC guarantee for login windows

- `capabilities/app.json` — `windows: ["main", "panel"]`, `local: false`,
  `remote.urls: ["http://127.0.0.1:*"]`, permissions `core:default` + app `default`. The port
  wildcard is deliberate and verified at runtime on the preferred port 17659, a busy-port random
  fallback (dummy listener on 17659 -> port 63737, `used_preferred=false`) and a forced fallback
  (62604); see §7 `origin-http`. An exact-origin runtime capability (`app.add_capability(CapabilityBuilder...)`) is
  the tighter alternative documented in `notes/tauri-api.md` §7.5.
- `capabilities/local-custom.json` — `windows: ["custom"]`, `local: true` (only for the
  `origin-custom` comparison).
- **`login-a` and `login-b` are not listed in any capability**, and no capability lists
  `www.nio.cn` / `*.nio.cn` / `*.nio.com` as a remote URL. The POC adds no initialization script,
  shim, or `window.nioAccount`/`window.nioTray` to login windows; Tauri/wry itself injects 9
  bootstrap user scripts (`WKUserContentController.userScripts`, observed `user_scripts_count=9`).
- Because of those bootstrap scripts, `window.__TAURI_INTERNALS__` exists in every webview
  (including login windows) as an object with an `invoke` function; however **every business invoke
  is rejected by the ACL**. In debug builds `invoke('ping')` fails with
  `ping not allowed on window "login-a" ... allowed on: [windows: "custom"], [windows: "main", "panel", URL: http://127.0.0.1:*]`
  (and `plugin:app|version` likewise); in the release build the text is
  `Command ping not allowed by ACL`. This was verified at runtime in `cookie-js-http`,
  `login-capture` and `nio-probe` (synthetic local origin and real `https://www.nio.cn/`).
- `withGlobalTauri` is `false`, so `window.__TAURI__` is `undefined`; Electron preload globals
  (`require`/`process`/`module`/`exports`/`Buffer`/`__dirname`/`__filename`) are also undefined
  (`no_preload_globals`).

---

## 6. Login subsystem (`src/login.rs`, `src/cookie.rs`, `src/parse_web_login.rs`)

| Aspect | Implementation |
|---|---|
| Labels / URL | `login-a` / `login-b`, `WebviewUrl::External("https://www.nio.cn/")` |
| Size / title | 1200×825, `蔚来官网登录 · www.nio.cn` |
| Interactive | visible + focused, deadline 5 min (300 000 ms), no settle timer |
| Hold-open (debug only) | `POC_HOLD_OPEN=1` (together with `POC_OPEN_DEVTOOLS=1`) keeps a visible interactive login window open after `nio-account-info` capture so the native Web Inspector can be used to read the full cookie; gate = `show && !hidden && env == "1"`, compiled out of release; hidden renewal and hidden autotest windows are never held open |
| Hidden renewal | `visible(false)`, `focused(false)`, deadline 30 s (30 000 ms), 8 s settle read after page load, `background_throttling(Disabled)` |
| Navigation guard | `on_navigation`: production = `https:` only and host matching `(^|\.)nio\.(cn\|com)$`; synthetic autotests pass a loopback `test_origin` that switches the guard to exact loopback origin (so disallowed targets and redirects are still blocked at runtime) |
| Popups | `on_new_window` → `NewWindowResponse::Deny` |
| Downloads | `on_download` → `false` for `Requested` (wry cancels the download) |
| Permissions | `on_permission_request` → `PermissionResponse::Deny` (macOS: `WKUIDelegate.requestMediaCapturePermissionFor`) |
| Observation method | **Poll `WKHTTPCookieStore.getAllCookies` every 250 ms while the window is open** (main-thread dispatch, store retained inside the completion block). A `WKHTTPCookieStoreObserver` is feasible (see `notes/tauri-api.md` §5.6) but only signals "something changed"; polling yields full snapshots for the Electron `readLogin` filter, expiry filter and "unchanged vs prior" filter. |
| Capture filter | `read_login` = name `nio-account-info`, strip one leading `.`, accept only `nio.cn` / `www.nio.cn`, then `parse_web_login(value, expiresDate)`; ignore expired (`expiresAt <= now`) and unchanged (`token` + `expiresAt` equal to prior) |
| Settle read (hidden) | 8 s after page-load `finished`: first parseable `nio-account-info` in the store (no unchanged filter), or `None` |
| Close on capture | by default the window is destroyed in `finalize()` (route unregistered first) and the outcome recorded; with debug `POC_HOLD_OPEN=1` on a visible interactive window the window stays open (`capture_held=true`) until the user closes it or clicks **Cancel active**, and that close then finalizes the captured login as `cookie-change` (`ok=true`) |
| Timeout / close | timeout → `官网响应超时，请稍后重试`; interactive close/cancel → `已取消登录`; hidden close → `None` |

**Deviations / limitations (honest):**
- Cookie observation uses 250 ms `getAllCookies` snapshot polling, not
  `WKHTTPCookieStoreObserver`: removed cookies are not reported as events. `login-capture`
  runtime-tests that a cookie removed out-of-band before the poll window is ignored (no
  capture/outcome), and an empty snapshot never qualifies.
- Tauri 2.13's `on_page_load` reports `Started`/`Finished` but no HTTP status, so the Electron
  `did-navigate status >= 400` error path is not available in the login controller. Load failures
  surface as the deadline timeout. (`nio-probe` records navigation timing where available.)
- WKWebView has no `flushStore` equivalent; persistence relies on WebKit flushing on window
  teardown/process exit (tested in §7).
- `NSHTTPCookie` has no public HTTPOnly property key, so injected cookies are not HttpOnly — same
  as Electron `seedSiteCookie`.
- WebKit clamps cookie lifetime to ~400 days (not hit by 7-day test expiries).

**`parseWebLogin` port** (`src/parse_web_login.rs`): JS-compatible `decodeURIComponent`, `??`
nullish coalescing, `Number()`/`String()` coercion, ASCII token regex `^[\w.~+/-]{16,8192}={0,2}$`,
lenient base64url JWT payload decode, `epochMs` (< 1e11 = seconds, else ms), cookie-expiry minimum.
`cargo test` asserts all 26 cases in `fixtures/session/vectors.json#parseWebLogin` plus boundary
cases (token length 15/16/8192/8193, `=` counts 0–3, expiry `0`/negative/`1e11`/numeric strings,
cookie min seconds/ms/zero, malformed percent escapes and JWT payloads, non-object JSON, `String`
coercion).

---

## 7. Synthetic autotests

All modes are driven by `POC_AUTOTEST=<mode>`:

```bash
POC_AUTOTEST=cookie-js-http POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
```

- One JSON result line is written to **stdout** (`{"mode":...,"pass":true,"details":{...,"checks":{...},"failed":[]}}`);
  all logging goes to stderr.
- If `POC_EVIDENCE_DIR` is set, pretty JSON is written to `<dir>/<mode>.json` (or set
  `POC_EVIDENCE_FILE=<path>` instead).
- Exit code `0` = pass, `1` = fail (including `harness_error`). `nio-probe` exits `1` with
  `status: "BLOCKED"` or `"HTTP_ERROR"` if the live site is unreachable — that is a recorded
  result, not a fake pass.
- `cookie-persist-set` terminates via a real **SIGKILL** (`extern "C" kill(getpid(), 9)`) immediately
  after emitting evidence (no window destroy, no graceful exit; bash records exit `137` = 128+9).

Run everything (debug build + `cargo test` + all modes, 3× persistence pair):

```bash
./scripts/run-autotests.sh            # logs -> evidence/ and evidence/logs/, exit codes -> evidence/verification/logs/exit-<tag>.txt, summary -> evidence/autotest-summary.txt
```

The recorded evidence additionally includes 3 persistence delay pairs (`100`/`500`/`2000` ms) and
3 release-binary smoke runs, executed separately; see `evidence/results.json.commands`.
`evidence/autotest-summary.txt` is rebuilt from the latest per-mode evidence files with
`scripts/summarize-evidence.py` (it is not a single `run-autotests.sh` execution).

### Modes

| Mode | What it does | Evidence |
|---|---|---|
| `cookie-js-http` | Opens `login-a` (store A, hidden) at `/login-set`, which sets a JS cookie via `document.cookie` plus `Set-Cookie` HttpOnly / Secure+SameSite=Strict / session HttpOnly cookies. Enumerates store A, B and default store via `getAllCookies`; verifies all fields (name, value, domain, path, expires, secure, httpOnly, sameSite, sessionOnly). Probes the login webview: `window.__TAURI_INTERNALS__` is present (`object`, `invoke` function) but `invoke('ping')` and `plugin:app\|version` are ACL-rejected; `nioAccount`/`nioTray`/`__TAURI__` and Electron preload globals are undefined; `document.cookie` hides HttpOnly, server echo shows HttpOnly was sent, `window.open` denied, 6 disallowed navigations + a 302 to `https://evil.com` blocked, same-origin 302 allowed, `/download` denied; `login_webview_is_inspectable_matches_build` records `WKWebView.isInspectable` (true debug / false release). 26 checks. | `evidence/cookie-js-http.json` |
| `cookie-persist-set` | Clears store A, opens `login-a` at `/persist-set` (persistent HttpOnly `Set-Cookie` + JS Max-Age cookie), polls until visible, emits evidence, then terminates with a real SIGKILL (`kill(getpid(), 9)`; bash exit 137). `POC_PERSIST_EXIT_DELAY_MS` (default 0) adds a delay. 2 checks. | `evidence/cookie-persist-set.json` |
| `cookie-persist-verify` | New process; reads store A/B/default without loading any page; verifies `poc_persist_cookie` (value, HttpOnly, path, domain, SameSite=Lax, expiry ~30 d) and JS cookie persistence (`persist_js_cookie_persisted`) plus B/default isolation. 4 checks. | `evidence/cookie-persist-verify.json` |
| `cookie-clear` | Sets markers (cookies + `localStorage` + IndexedDB `poc_idb` + CacheStorage `poc_cache_a/b`) in A and B via `/set-store-a` / `/set-store-b`; destroys windows; records the before-clear data types (Cookies, IndexedDBDatabases, FetchCache, LocalStorage); clears only A; verifies A cookies/records/IndexedDB/CacheStorage/localStorage gone (reopens `/read-storage`), 8 consecutive empty reads; reopens B and verifies its cookies + localStorage + IndexedDB + CacheStorage intact; default untouched. 14 checks. | `evidence/cookie-clear.json` |
| `cookie-rotation` | A and B get distinct cookie sets; verifies cross-store isolation; clears B; verifies B empty and A intact. | `evidence/cookie-rotation.json` |
| `cookie-inject` | Injects `nio-account-info` (`.nio.cn`, `/`, Secure, SameSite=Lax, `floor(expiresAt/1000)`) via `WKHTTPCookieStore.setCookie`; verifies attributes, exact `encodeURIComponent(JSON.stringify(...))` value (key order), `parseWebLogin` round-trip, isolation, and the no-expiry default (now + 604800 s). Cleans up A/B afterwards. | `evidence/cookie-inject.json` |
| `origin-http` | Starts the server (17659 or fallback), creates `main` at `http://127.0.0.1:<port>/` with capability `local-http-main-panel`. The page runs the origin self-test and reports via `report_origin_test`: `invoke('ping')` → `pong`, relative `fetch('/api/ping')` → 200 (server log confirms Host/port), canvas 64×64 non-empty, synthetic drag events observed. Capability checks are config-derived: embedded `capabilities/app.json` windows/local/remote wildcard must match the bound origin, and real `invoke('ping')` + `report_origin_test` must be ACL-accepted with port-mode consistency. Run twice by the script (normal + `POC_FORCE_PORT_FALLBACK=1`); additionally recorded with a dummy listener holding 17659 and `POC_FORCE_PORT_FALLBACK` unset (random port 63737, `used_preferred=false`, `forced_fallback_env=null`). 9 checks. | `evidence/origin-http.json`, `evidence/logs/origin-http.stdout.json`, `evidence/logs/origin-http-forced-fallback.stdout.json`, `evidence/logs/origin-http-busy-fallback.stdout.json` |
| `origin-custom` | Creates `custom` at `WebviewUrl::App("custom.html")` → `tauri://localhost/custom.html`; verifies invoke, relative fetch, canvas, drag; records `location.origin` and unknown-path behavior (`/api/missing` → 500 `asset not found: api/missing`). | `evidence/origin-custom.json` |
| `nio-probe` | Loads `https://www.nio.cn/` in store A in a hidden `login-a` window with the production guard; waits for `didFinishNavigation` up to `POC_PROBE_TIMEOUT_MS` (default 20 s) then `POC_PROBE_SETTLE_MS` (default 2.5 s); reports status (`LOADED`/`HTTP_ERROR`/`BLOCKED`), title, UA, navigation timing, resource domains from `performance.getEntriesByType('resource')`, captcha/Tongdun script matches, load events, nav counters, and the no-IPC probe. | `evidence/nio-probe.json` |
| `login-capture` (extra) | `login-a` at `/login-plain`; **visible** interactive login window introspection via the production builder path (`show=true`: window_visible/key/main=true, app_is_active=true, 1200×825, styleMask 32783, policy raw 2, `is_inspectable=true`, `user_scripts_count=9`, `devtools_open=false` without `POC_OPEN_DEVTOOLS`); hidden-window introspection; no-IPC probe while open; Electron webPreferences equivalence (`window.webkit.messageHandlers=[]` + no preload/Node globals); removed-cookie scenario: inject valid `nio-account-info`, confirm enumeration, delete it out-of-band (`WKHTTPCookieStore.deleteCookie`, 30.1 ms), launch hidden interactive `login-a`, wait 1200 ms (>4×250 ms poll) — window stays open, login active, no outcome/saved login, cookie absent during polling; then inject a live cookie and verify the 250 ms poller captures it (`cookie-change`, 56.6 ms), window closes, token redacted everywhere except in-memory state. 12 checks (round-4 refreshed). | `evidence/login-capture.json` |
| `login-lifecycle` (extra) | Hidden renewal: (a) rotation captured before the 8 s settle (inject→capture 89.8 ms, elapsed 2106.2 ms; `renewal_change=rotated`); (a2) extended expiry (same token, later expiry) captured (198.8 ms, elapsed 784.4 ms; `renewal_change=extended`); (b) unchanged cookie ignored until the 8 s settle read returns it at 8161.9 ms (`renewal_change=unchanged`); (c) deadline timeout (1.5 s override, 1684.4 ms) → `官网响应超时，请稍后重试` (renewal_change null); (d) interactive cancel (593.8 ms) → `已取消登录` (null). Also asserts the hidden renewal window is not visible/key/main/miniaturized and does not change `NSApp.isActive`, adds an **active-app baseline** (visible main window + `NSApplication.activate`: `app_is_active=true` before/during, key window stays the main window, hidden window never key/main), and that `background_throttling(Disabled)` maps to `WKPreferences.inactiveSchedulingPolicy` raw 2 (`none`) while hidden-window JS timers keep running (50 ms timer 7 ticks at `[53,104,155,207,259,310,1139] ms`, 250 ms timer 4 ticks in 1206.4 ms; cadence is slowed, not full-rate). Round 4 also ran this mode with `POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1` (10/10; hidden renewal unaffected). 10 checks (round-4 refreshed). | `evidence/login-lifecycle.json`, `evidence/verification/logs/login-lifecycle-hold-open-env.stdout.json` |
| `ui-commands` (extra) | Drives the Tauri command layer from the main page (`get_status`, `inject_token`, `clear_store`, `login_cancel`, `login_start` error paths, `ping`) and verifies redaction, config-derived capability summary, `login_windows_in_capabilities=false`, that the raw token never appears in responses/status, and `identity_paths_resolved_readonly` (dev/unbundled identifier + `app_data_dir`/`app_cache_dir`/`app_log_dir` resolved via `tauri::path::PathResolver`, exists=false, WKWebView store root by executable name exists / by identifier absent). Command-layer only: login-window IPC assertions live in `cookie-js-http`/`login-capture`. 10 checks (round-4 refreshed; inject_token readback visible after 2.80 ms). | `evidence/ui-commands.json` |
| `tray` (extra, GUI) | Creates the tray icon + hidden `panel` window loading `/panel.html`; verifies template icon, tooltip/title, menu items, panel origin + capability `ping`, UI rows, first toggle show, placement formula vs actual bounds, NSWindow level 101, collectionBehavior 321, vibrancy (Popover/FollowsWindowActiveState/radius 12/tag), runtime `window_options` introspection (NSWindow frame/styleMask/isOpaque/backgroundColor alpha/movable/visible-key-main; WKWebView `drawsBackground` KVC, `inactiveSchedulingPolicy`, user script count), 350 ms debounce timings, and `WindowEvent::Focused(false)` hide within 500 ms. `POC_TRAY_SCREENSHOT=<path>` additionally captures the screen with `screencapture -x` while the panel is visible. Skip with `POC_SKIP_TRAY=1`. 28 checks (round-3 retained; `src/tray.rs` unchanged in round 4). | `evidence/tray.json`, `evidence/tray-panel-autotest.png` |
| `hold-open-check` (targeted, not in `run-autotests.sh`) | With `POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1`: verifies the hold-open gate vectors, visible interactive login window with Inspector open, synthetic cookie capture held open (`capture_held=true` 60.0 ms, window still open 1500 ms after capture, no business IPC while held), and manual close finalizing `cookie-change` `ok=true` in 62.4 ms (full token in memory only). Debug 6 checks; release 3 checks (both env vars set: compiled out, `devtools_open=false`, `is_inspectable=false`, auto-closes 62.2 ms). | `evidence/verification/logs/hold-open-check.stdout.json`, `release-hold-open-check.stdout.json` |

Environment variables: `POC_AUTOTEST`, `POC_EVIDENCE_DIR`, `POC_EVIDENCE_FILE`,
`POC_FORCE_PORT_FALLBACK=1`, `POC_PERSIST_EXIT_DELAY_MS`, `POC_PROBE_TIMEOUT_MS`,
`POC_PROBE_SETTLE_MS`, `POC_OPEN_DEVTOOLS=1` (debug-only: opens the native Web Inspector for a
visible interactive login window; ignored by hidden renewal windows and in release builds),
`POC_HOLD_OPEN=1` (debug-only: keeps that same visible interactive login window open after
`nio-account-info` capture until manual close/Cancel active; gate `show && !hidden && env == "1"`;
ignored by hidden renewal/autotest windows and compiled out of release builds). Use
`POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` together for the R9 full-token retrieval route (§8).

### Results of the recorded run

Authoritative status lives in `evidence/results.json` (schema
`nio-mate-tauri-poc-verification-results-v1`, `generated_at_utc: 2026-12-25T03:09:36Z`) and
`REPORT.md`: matrix 70 rows — **PASS 19 / PENDING_USER 9 / FAIL 42 / BLOCKED 0**.

Round 4 rebuilt the current source (`cargo build`, `cargo build --release --features
custom-protocol`, `cargo test`) on 2026-12-25 05:13 local (2026-12-24T21:13Z) and refreshed
`cookie-js-http`, `login-capture`, `login-lifecycle`, `ui-commands`, the 3 release smoke runs,
`devtools-hook-check`, and added the targeted `hold-open-check` (debug + release),
`login-lifecycle-hold-open-env` and `origin-http-busy-fallback` runs. Retained round-3 evidence
(17:29–18:20Z; the retained modes' code paths and core modules were not changed in round 4 — round 4 changed src/autotest.rs [new hold-open-check mode], src/login.rs [POC_HOLD_OPEN gate], src/state.rs and src/control_ui.html): `cookie-clear`, `cookie-rotation`,
`cookie-inject`, the 6 persistence pairs, `origin-http` preferred 17659 and forced 62604,
`origin-custom`, `tray`, `nio-probe`, interactive smoke and TLS baseline. `evidence/autotest-summary.txt`
is generated from the current per-mode logs by `scripts/summarize-evidence.py` (including the round-4
targeted runs and retention note).

- Build/tests: `cargo test` → **35 passed / 0 failed** (`evidence/cargo-test.log`; includes
  `login::tests::hold_open_gate_only_visible_interactive_and_env_one`); debug binary 33,378,512 B
  @ 2026-12-24T21:13:40Z, release binary 13,977,328 B @ 2026-12-24T21:13:55Z
  (`evidence/cargo-build.log` Finished dev in 5.32s; `evidence/cargo-release-build.log` Finished
  release in 14.66s; `evidence/verification/logs/environment.log` refreshed 2026-12-25T03:09:36Z).
- `cookie-js-http` (26/26, 8.75 s, round-4 refreshed): store A = `poc_http_cookie` (httpOnly true,
  sameSite `lax`), `poc_secure_cookie` (secure true, sameSite `strict`), `poc_session_cookie`
  (httpOnly true, sessionOnly true, expires null, sameSite `none`), `poc_js_cookie` (httpOnly false,
  sameSite `lax`). Store B and default store empty. Login window: `internals: "object"`,
  `invokeFn: "function"`, `invokeOk: false`; `nioAccount`/`nioTray`/`__TAURI__` and preload globals
  undefined; popup denied (1), download denied (1), 6 navigations blocked, same-origin redirect
  allowed; `is_inspectable=true` (debug).
- Persistence (6 set/verify pairs; exit delays 0 / 0 / 200 ms from the harness plus 100 / 500 /
  2000 ms extra; round-3 retained): cookie observed **181.1–188.8 ms** after launch; process 1
  emits evidence then terminates via real **SIGKILL** (bash exit **137**; after `kill()` it blocks
  until SIGKILL is delivered, no `abort()` fallback); process 2 finds the HttpOnly cookie and the JS
  cookie with identical attributes (`evidence/logs/cookie-persist-exit-status.txt`).
- `cookie-clear` (14/14, 9.93 s; round-3 retained): A and B get cookies + localStorage + IndexedDB +
  CacheStorage markers; A's before-clear records are Cookies, IndexedDBDatabases, FetchCache,
  LocalStorage; clearing A removes 1 record + 3 cookies, 8 consecutive empty reads; reopened A shows
  `ls:null`, `idb:null`, `cacheKeys:[]`, empty `document.cookie`; store B cookies and its
  localStorage/IndexedDB/CacheStorage remain intact; default untouched.
- `cookie-inject` (9/9; round-3 retained): injected cookie read back as domain `.nio.cn`, path `/`,
  secure true, httpOnly false, sameSite `lax`, expires `floor(expiresAt/1000)`; decoded JSON matches the injected cookie JSON byte-for-byte (now with `access_token`); `parseWebLogin` round-trips token/user/expiry.
- `login-capture` (12/12, 9.94 s, round-4 refreshed): **visible** interactive login window runtime
  introspection (window_visible/key/main=true, `app_is_active=true`, 1200×825, styleMask 32783,
  policy raw 2, `is_inspectable=true`, `user_scripts_count=9`, `devtools_open=false`); Electron
  webPreferences equivalence (`window.webkit.messageHandlers=[]`); live cookie captured **56.6 ms**
  after injection (250 ms poll, `window_closed=true`); removed-cookie scenario ignored (deleted
  out-of-band before polling, delete_call_ms 30.1, 1200 ms wait, no capture or outcome); hidden
  window introspection (window_visible=false); full token only in memory.
  `POC_OPEN_DEVTOOLS=1` run (hold-open unset): `visible_login_window.devtools_open=true`,
  `window_closed=true`, inject→outcome 65.2 ms
  (`evidence/verification/logs/devtools-hook-check.stdout.json`).
- `hold-open-check` (targeted; round 4): debug with `POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1` → **6/6**
  (`hold_open=true`, `devtools_open=true`, capture held 60.0 ms after injection, window still open
  1500 ms after capture, no business IPC while held, manual close finalizes `cookie-change` `ok=true`
  in 62.4 ms, full token in memory only); release with both env vars set → **3/3** (compiled out,
  `devtools_open=false`, `is_inspectable=false`, auto-closes 62.2 ms).
  `login-lifecycle` with both env vars → 10/10 (hidden renewal unaffected).
- `login-lifecycle` (10/10, 56.93 s, round-4 refreshed): rotation outcome elapsed **2106.2 ms**
  including ~1.2 s hidden-window introspection/timers before injection (inject→capture **89.8 ms**,
  before the 8 s settle; `renewal_change=rotated`); extended expiry (same token, later expiry)
  inject→capture **198.8 ms** (elapsed 784.4 ms; `renewal_change=extended`); unchanged → settle at
  **8161.9 ms** returning the prior cookie (`renewal_change=unchanged`); timeout at **1684.4 ms**
  with `官网响应超时，请稍后重试`; cancel at **593.8 ms** with `已取消登录`; hidden renewal window
  not visible/key/main, `NSApp.isActive=false` unchanged; **active-app** variant: `app_is_active=true`
  before/during with a visible main window, key/main window stayed main, hidden window never
  key/main; `inactiveSchedulingPolicy` raw 2 (`none`) with 50 ms timer 7 ticks
  `[53,104,155,207,259,310,1139] ms` and 250 ms timer 4 ticks over 1206.4 ms (cadence slowed,
  recorded honestly).
- `origin-http` (9/9 each): preferred port **17659** (209 ms, `used_preferred=true`; round-3
  retained); busy-port fallback with a dummy TCP listener holding 17659 (PID 50051) and
  `POC_FORCE_PORT_FALLBACK` unset → random port **63737** (209.9 ms, `used_preferred=false`,
  `forced_fallback_env=null`; round 4); `POC_FORCE_PORT_FALLBACK=1` → port **62604** (232 ms,
  `used_preferred=false`; round-3 retained). The config-derived wildcard capability check and
  runtime ACL/ping check pass on all three (`ping` → `pong`, `report_origin_test` accepted).
  Canvas 2048 opaque pixels; drag events `dragstart`/`dragenter`/`dragover`/`drop`/`dragend` each
  observed once.
- `origin-custom` (5/5, 0.22 s; round-3 retained): `location.origin = "tauri://localhost"`, invoke
  works, relative fetch 200, canvas/drag OK; unknown path fetch returns **500 `asset not found:
  api/missing`** (no SPA fallback observed in this Tauri build).
- `ui-commands` (10/10, 4.23 s, round-4 refreshed): command layer and redaction pass; capabilities
  are config-derived and `login_windows_in_capabilities=false`; `identity_paths_resolved_readonly`:
  identifier `local.niomate.tauri-poc`, `app_data_dir = app_local_data_dir = app_config_dir =
  ~/Library/Application Support/local.niomate.tauri-poc` (exists=false),
  `app_cache_dir = ~/Library/Caches/local.niomate.tauri-poc` (exists=false),
  `app_log_dir = ~/Library/Logs/local.niomate.tauri-poc` (exists=false); WKWebView store root
  `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore` exists with stores A/B, the identifier-keyed
  root does not exist; inject_token readback visible after 2.80 ms.
- `tray` (28/28, 3.19 s; round-3 retained; `src/tray.rs` unchanged in round 4): runtime
  `window_options` introspection (NSWindow frame 342×470 pt, level 101, collectionBehavior 321,
  `has_shadow=false`, `is_opaque=false`, `background_color_alpha=0.0`, styleMask 32768, WKWebView
  `drawsBackground=false` KVC, `inactiveSchedulingPolicy` raw 1, `user_scripts_count=9`), tray rect
  `(2679,0) 66×30`, panel `(2541,36) 342×470`, focus-hide latency **15.5 ms**, screenshot
  `evidence/tray-panel-autotest.png` 7,438,172 B; crop `evidence/verification/tray-panel-autotest-crop.png`
  292,041 B (520×540, offset y=0 x=2451).
- `nio-probe` (2/2, 20.35 s; round-3 retained): `status: LOADED`, title `NIO蔚来汽车官方网站`,
  207 resources across 18 domains including `cdn-public.nio.com` (**175**), `cstaticdun.126.net`
  (NetEase captcha: `load.min.js`, `ir.2.0.13.min.js`, `core-optimi...`),
  `palm.nio.com/static/fm.js` (Tongdun Black-Box; also requested `web3_8/profile.json`),
  `c.dun.163.com`, `ir-sdk.dun.163.com`, `necaptcha.nosdn.127.net`,
  `gateway-front-external.nio.com`, `sensors.nio.com`, `hm.baidu.com`, `hotjar`. UA:
  `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)`.
  `didFinishNavigation` had not fired within 20 s (`readyState: interactive`), and
  `PerformanceNavigationTiming.responseStatus` was unavailable (`null`); status is therefore
  `LOADED` based on the rendered document. No-IPC probe on the real origin: `internals: "object"`,
  `invokeOk: false`. Two `about:blank` navigations were rejected by the guard (initial frame); the
  main document loaded.
- Release smoke (round-4 refreshed; `is_dev=false`): `origin-http` 9/9 (214 ms), `origin-custom`
  5/5 (199 ms), `cookie-js-http` 26/26 (8698 ms) with release ACL text `Command ping not allowed by
  ACL` and `is_inspectable=false`.
- Interactive route smoke (round-3 retained, 2026-12-24T17:35:51Z): preferred port 17659, `/` 200
  (21638 B), `/panel.html` 200 (5007 B), `/api/panel` 200 (364 B), `/api/ping` 200 (122 B),
  tray+panel ready, SIGTERM → exit 143, no leftover process.

---

## 8. Interactive NIO login procedure (real account)

1. Start the app: `./target/debug/nio-mate-tauri-poc` (or the release binary). The main window opens
   the control UI at `http://127.0.0.1:<port>/`. The header shows the origin/port; the
   "Origin self-test" card should show PASS for ping, relative fetch, canvas and drag.
2. Click **Login A** (or **Login B**). A visible 1200×825 window titled `蔚来官网登录 · www.nio.cn`
   opens at `https://www.nio.cn/` pinned to store A (or B). The POC injects nothing into that window
   (Tauri/wry bootstrap scripts only; business IPC is ACL-rejected, see §5).
3. Complete login on the NIO site as a normal user:
   - **SMS**: enter phone number, request the verification code, enter the SMS code.
   - **Password**: enter account + password.
   - **NetEase captcha** (`cstaticdun.126.net`): solve the slider/puzzle when the site shows it
     (requested by `send-code` / login; `captcha_id` is handled by the site itself).
   - **Tongdun Black-Box** (`palm.nio.com/static/fm.js`): generated automatically by the page's own
     JavaScript; there is nothing to click. `nio-probe` shows the script and its `profile.json`
     request load in WKWebView, but **whether the server accepts WebKit's fingerprint is only
     decided by a real login** (P3 in the desktop spec) — record the result honestly.
   - Popups (`window.open`), downloads and camera/microphone permission prompts are denied by the
     login window; use the in-page flow only. Do not close the window while waiting.
4. **What PASS looks like**: by default the login window closes by itself as soon as the site
   writes the `nio-account-info` cookie for `nio.cn` / `www.nio.cn` (within ~250 ms of the cookie
   appearing; measured 56.6 ms in the round-4 `login-capture`). With the debug-only
   `POC_HOLD_OPEN=1` the visible interactive window instead stays open after capture
   (`capture_held=true`) until you close it or click **Cancel active**; that close finalizes the
   captured login as `method: cookie-change`, `ok: true` (see §8 "Inspecting" and `REPORT.md`
   §6.8). In the control UI:
   - "Captured logins" for that account shows `result: ok`, `method: cookie-change`,
     `elapsed_ms`, `user_id`, `expires`, and `token: xxxx…[redacted:N chars]`.
   - "Store A cookies" lists `nio-account-info` with domain `.nio.cn` (or `www.nio.cn`), path `/`,
     `httpOnly` as reported (Electron's site cookie is JS-visible), `secure`, `sameSite`, expiry,
     and a redacted value plus `parsed login` (user id, expiry, redacted token).
   - The full token is never shown, logged, or written to evidence.
   - If login instead returns to a page without a cookie, the window stays open until you close it
     (→ `method: closed`, error `已取消登录`) or the 5-minute deadline fires
     (`官网响应超时，请稍后重试`).
5. **Renew A (hidden) / Renew B (hidden)**: opens `login-a`/`login-b` hidden and unfocused for 30 s
   against `https://www.nio.cn/`, with an 8 s settle read after page load. It requires a prior
   login for that account (from a real capture or from **Inject test token**). PASS looks like
   `method: cookie-change` (rotated/extended cookie captured before settle) or `method: settle`
   (unchanged cookie returned after 8 s); a missing/expired session ends with `method: settle`,
   `ok: false`. The window is destroyed afterwards and never appears on screen.
6. **Inject test token**: pick account A/B, enter a token (≥16 chars of `[\w.~+/-]`, up to 8192,
   optional trailing `=`), user id and days; the command injects `nio-account-info` into that store
   in the real-site `nio-account-info` JSON shape (`access_token`; Electron `seedSiteCookie` used `token`) with `.nio.cn`, `/`, Secure, SameSite=Lax, `floor(expiresAt/1000)` or now+7 days and records it as the account's prior login so **Renew … (hidden)** can be tried
   without a real login. The readback table shows the cookie metadata and parsed login (redacted).
7. **Clear A / Clear B**: deletes cookies via `deleteCookie`, removes all website data types via
   `fetchDataRecords`/`removeData`, and verifies the store stays empty (the other store and the
   default store are untouched). Close any active login window for that store first.
8. **Cancel active**: destroys the active login window (interactive → `已取消登录`).

**Known interactive caveats:** the server prefers port 17659 and falls back to a random port when it is busy; the main window and capability follow the actual port automatically. Debug builds expose the native Web Inspector (see below); the panel still hides on blur when DevTools is open (T5 unimplemented), while login windows have no blur-hide path and stay visible when focus moves (needed for Web Inspector); do not rely on the panel staying visible while DevTools is open. HTTP
status codes from the login site are not observable through the Tauri API (timeout covers hangs).
A login window is a single WKWebView; if the site opens OAuth/third-party popups they will be
denied by design.

**Inspecting the login webview (debug build only):** start the debug binary with
`POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1 ./target/debug/nio-mate-tauri-poc` and click **Login A**.
`POC_OPEN_DEVTOOLS=1` opens the native Web Inspector for the visible interactive login window, and
`POC_HOLD_OPEN=1` keeps that window (and the Inspector) **open after the controller captures
`nio-account-info`** instead of auto-closing ~250 ms later. Both hooks are debug-only
(`#[cfg(debug_assertions)]`), gated to `show && !hidden && env == "1"`, compiled out of release
builds, and never apply to hidden renewal windows. The control UI active-login line changes to
`hold-open (debug POC_HOLD_OPEN=1): cookie captured — close window to finalize`; closing the
window (or **Cancel active**) finalizes the captured login as `cookie-change` `ok=true` (~62 ms).
If `POC_HOLD_OPEN` is unset (or in a release build), the window auto-closes on capture and the
Inspector disappears with it — use the hold-open route whenever you need to read the full cookie
or observe the page/network after capture.

Use the Inspector for network/console/TLS/captcha observation and for **R9 full-token retrieval**:
with the window held open, open **Storage → Cookies → `https://www.nio.cn` / `.nio.cn` →
`nio-account-info` → Value**, copy it to the clipboard, and decode it in memory to the token
without printing it or writing it to a file (clipboard-only command in `REPORT.md` §6.8.2), then
paste into the control UI `Token` field and clear the clipboard (`pbcopy < /dev/null`). Do **not**
screenshot the Value column or paste the value/header into files, terminals, chat, REPORT or
evidence; record only Domain/Path/Expires/HttpOnly/Secure/SameSite and the value length (and
compare with the control UI's `[redacted: N chars, sha256:…]`). To observe the injected session,
click **Login A** with both env vars set: the first poll captures the injected cookie and holds the
window open, so the Inspector's Network/Console/DOM can show whether `www.nio.cn` treats it as
logged in (record only presence/domain/status). Hidden renewal windows are never held open and
are not inspectable via the built-in Inspector (Safari Develop-menu attachment is not
runtime-verified). R9 PASS on 2026-12-25 after retrieving and injecting a real token (`access_token` seed field; the first `token`-field attempt was not recognized by the site); see `evidence/interactive/inject.md`.
The release binary has no Web Inspector; the control UI and evidence only show redacted
`nio-account-info` values. See `REPORT.md` §6.2 and §6.8.

---

## 9. Evidence capture

- Every autotest writes `<POC_EVIDENCE_DIR>/<mode>.json` (pretty JSON with `platform`, `pass`,
  `duration_ms`, `details.checks`, `details.failed`, plus raw snapshots/diagnostics).
- `scripts/run-autotests.sh` additionally saves `evidence/cargo-build.log`, `evidence/cargo-test.log`,
  per-run stdout/stderr under `evidence/logs/`, each run's exit code under
  `evidence/verification/logs/exit-<tag>.txt`, and the summary in `evidence/autotest-summary.txt`.
- Cookies named `nio-account-info` are always redacted (`value_redacted: true`, length + SHA-256
  prefix only; `RedactedLogin` shows a 4-char token prefix and length). Synthetic `poc_*` cookies
  and server logs keep their values so the checks are auditable.
- `notes/build-core.md` records the build report, exact commands, results and deviations.
- The release build log is `evidence/cargo-release-build.log`.
- `evidence/results.json` is the verification baseline (schema
  `nio-mate-tauri-poc-verification-results-v1`); matrix statuses in it and `REPORT.md` are
  authoritative over this README. `evidence/autotest-summary.txt` is rebuilt from the latest
  per-mode evidence files with `scripts/summarize-evidence.py`;
  `evidence/verification/logs/environment.log` is the current environment snapshot (refreshed
  2026-12-25T03:09:36Z; WebKit/Safari versions, rustc/cargo 1.100.1, round-4 binaries 33,378,512 /
  13,977,328 B, 35 tests, full build logs with 5.32s / 14.66s);
  `evidence/verification/commands-*.tsv` (including `commands-targeted-round4.tsv`) index the
  recorded invocations and `evidence/verification/logs/exit-<tag>.txt` record each run's exit code.
- `scripts/crop-tray-screenshots.sh` reproduces `evidence/tray-panel-crop.png`,
  `evidence/tray-menu-crop.png` and `evidence/verification/tray-panel-autotest-crop.png` from the
  full-screen captures with built-in `sips` (crop offsets documented in the script).

---

## 10. Observed WebKit behaviours to know about

These were found while making the synthetic tests reliable; they matter for the real app:

1. **Destroying the last webview of a custom store tears the store session down asynchronously.**
   `getAllCookies` can transiently return empty (~0.1–1.8 s) and then show the persisted cookies
   again; cookies are not lost. `destroy()` returns before teardown completes, so wait for the
   window to be gone plus a short settle before reading/writing that store.
2. **Clearing a store during/just after that reload can be undone by stale in-memory cookies**
   (they can reappear ~0.2–0.6 s after `removeData`, even though the on-disk cookie file is gone).
   `clear_store_sync` therefore deletes cookies via `deleteCookie` *before* `removeData` and then
   verifies emptiness for 8 consecutive reads (~1.6 s), deleting anything that reappears.
3. **`setCookie` without any webview attached to the store is visible only after ~2 s** (flush +
   reload of the store). `inject_token` and the tests poll for the readback instead of assuming
   immediate visibility. With a webview open in the store, writes are visible within the 250 ms
   poll window.
4. **`on_download` → `false`** cancels the download; wry logs `Download failed with error: cancelled`
   to stderr and the `on_download` counter is incremented once.
5. **`about:blank`** frame navigations are rejected by the strict guard (recorded as `nav_blocked`).

---

## 11. Tray icon and panel (`src/tray.rs`, `src/panel.html`)

Implemented in the POC; full implementation notes, commands, results and deviations are in
`notes/build-tray.md`.

- **Tray** (`nio-tray`): 18×18 template icon generated in code (raw RGBA "N" monogram), tooltip
  `NIO Mate`, menu-bar title `蔚来`, `show_menu_on_left_click(false)` /
  `show_menu_on_right_click(true)`, right-click menu with `Show Panel`/`Hide Panel` (label tracks
  visibility) and `Quit`. Left click uses `TrayIconEvent::Click.rect` (physical) as the anchor.
- **Panel** (`panel`): `http://127.0.0.1:<port>/panel.html` (capability `local-http-main-panel`:
  `windows: ["main", "panel"]`, remote `http://127.0.0.1:*`), 342×470, `decorations(false)`,
  `transparent(true)`, `always_on_top(true)`, `skip_taskbar(true)`, `resizable(false)`,
  `visible(false)`, `focused(false)`, `shadow(false)`, `visible_on_all_workspaces(true)`, navigation
  limited to the exact local origin, popups denied.
- **Native**: `NSWindow.level = NSPopUpMenuWindowLevel` (101), `collectionBehavior =
  CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle` (321), `hasShadow = false`,
  `hidesOnDeactivate = false`, `movable = false`; vibrancy via `window-vibrancy 0.9.0`
  (`NSVisualEffectMaterial::Popover`, `FollowsWindowActiveState`, radius 12) with
  `macOSPrivateApi: true` + `macos-private-api` feature.
- **Placement**: centered under the tray rect, `y = tray.bottom + 6`, clamped to the work area of
  the monitor containing the tray rect (`Monitor::work_area`, 8 px margin, height floor 240),
  scaled by the monitor's scale factor.
- **State machine**: `show()` = place → show → focus; `WindowEvent::Focused(false)` hides and sets
  `lastHiddenAt`; `toggle()` hides when visible, suppresses clicks within 350 ms of a hide, and
  otherwise shows. See `notes/build-tray.md` §2.
- **Interactive**: `./target/debug/nio-mate-tauri-poc` now also creates the tray and the hidden
  panel alongside the main window. `POC_TRAY_DEMO=1` skips the main window, shows the panel at the
  real tray rect after layout, and keeps running (used for the real-launch screenshot
  `evidence/tray-panel.png`).
- **Runtime readback / crops**: `POC_AUTOTEST=tray` introspects the live panel NSWindow/WKWebView
  (`window_options_runtime_introspected`, 28 checks) and its screenshot is
  `evidence/tray-panel-autotest.png` (7,438,172 B in the current run; panel placement changed to
  (2541,36)). Full values and caveats are in `notes/build-tray.md` §8 (current round-3 values; round 4 did not change `src/tray.rs` or re-run `tray`; §7 is historical round-1);
  `scripts/crop-tray-screenshots.sh` regenerates the crop images (the autotest crop uses offset
  y=0, x=2451 for the current capture).
