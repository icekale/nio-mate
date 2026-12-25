# Phase 2 Tauri POC Core — Build Report (`notes/build-core.md`)

Date: 2026-12-24. Machine: macOS 27.0 (build 26A428), arm64, no Tauri CLI. Toolchain: Rust 1.95.0 (Homebrew) for the original build and round 1; **round-3 rebuild (2026-12-25 01:29 local) used Rust 1.100.1 (Homebrew)** (`Cargo.toml` sets `rust-version = "1.95"`). This file records the original build plus the round-1, round-3 and round-4 remediation sections (§5 historical, §6 round 3, §7 round 4); the round-4 numbers in §7 are authoritative.
Worktree: `/Users/kale/NIO-Mate-poc` (branch `feat/tauri-poc`). App root: `/Users/kale/NIO-Mate-poc/poc/tauri-poc`.
`/Users/kale/NIO-Mate` was not touched.

## 1. What was built

Package `nio-mate-tauri-poc` (v0.1.0, identifier `local.niomate.tauri-poc`), a plain-cargo Tauri v2
macOS app:

| File | Contents |
|---|---|
| `src/parse_web_login.rs` | Rust port of `parseWebLogin` (JS `decodeURIComponent`, `??`, `Number()`/`String()` coercion, ASCII token regex, lenient base64url JWT `exp`, `epochMs`, cookie-expiry min), `readLogin` domain matrix, `seedSiteCookie` JSON/value/expiry helpers. 9 unit tests incl. all 26 fixture vectors. |
| `src/cookie.rs` | Fixed store UUIDs A/B; `WKWebsiteDataStore.dataStoreForIdentifier:`; `getAllCookies`, `setCookie`, `deleteCookie`, `fetchDataRecords` + `removeData` over `allWebsiteDataTypes`; main-thread dispatch with store retained inside completion blocks; `inject_site_cookie_sync` (`.nio.cn`, `/`, Secure, SameSite=Lax, expiry `floor(expiresAt/1000)` or now+604800); `clear_store_sync` (delete cookies → removeData → verify 8×200 ms, delete reappearing cookies). |
| `src/login.rs` | `login-a`/`login-b` window builder (1200×825, `profile_identifier`, `background_throttling(Disabled)`, `on_navigation`, `on_new_window → Deny`, `on_download → false`, `on_permission_request → Deny`, `on_page_load`), `LoginConfig::visible_and_focused()` (`show && !hidden`), production guard `https` + `(^|\.)nio\.(cn\|com)$`, synthetic loopback test-origin override, 250 ms `getAllCookies` polling controller, interactive 5 min / hidden 30 s deadlines, 8 s settle read, close-on-capture, cancel/close routing; `classify_renewal` (rotated/extended/unchanged/missing; `LoginOutcome.renewal_change`) and debug-only `POC_OPEN_DEVTOOLS=1` hook (visible interactive window only, `devtools_hook_requested` gate) and debug-only `POC_HOLD_OPEN=1` hold-open hook (visible interactive window only, `hold_open_requested` gate). 7 unit tests. |
| `src/webview_util.rs` | Native-side `evaluateJavaScript` (NSString/NSNumber handling) and async-IIFE probe helper; `webview_config_probe` (runtime `WKPreferences.inactiveSchedulingPolicy`, `drawsBackground` KVC, `WKUserContentController.userScripts` count, `WKWebView.isInspectable`); `NO_IPC_PROBE_BODY` (`typeof __TAURI_INTERNALS__`, `invoke('ping')`, `plugin:app\|version`, `nioAccount`, `nioTray`, `__TAURI__`, preload globals, `window.webkit` message handlers, metadata). No KVC override probe (WKWebView has no Electron `contextIsolation`/`nodeIntegration` keys). |
| `src/state.rs` | Shared state: active/last/history outcomes, in-memory full tokens (never serialized), cookie redaction (`nio-account-info` → length + sha256 prefix; `RedactedLogin` 4-char prefix + length), config-derived status snapshot (`app.capabilities`, `login_windows_in_capabilities`), `app_identity_paths()` (read-only identifier + `app_data_dir`/`app_local_data_dir`/`app_config_dir`/`app_cache_dir`/`app_log_dir` + WKWebView store-root existence; `get_status.app.identity_paths`), `LoginOutcome.renewal_change`, origin reports with condvar wait. |
| `src/commands.rs` | Tauri commands: `ping`, `report_origin_test`, `get_status`, `login_start`, `login_cancel`, `inject_token`, `clear_store` (all async/worker-thread so main-thread callbacks cannot deadlock); main window builder (`http://127.0.0.1:<port>/`), custom window builder (`tauri://localhost`), interactive startup. |
| `src/server.rs` | `std::net::TcpListener` server on 127.0.0.1:17659 (fallback to OS port on `AddrInUse` or `POC_FORCE_PORT_FALLBACK=1`), request log, routes `/`, `/api/ping`, `/api/echo-cookie`, `/login-set`, `/login-plain`, `/persist-set`, `/set-store-a`, `/set-store-b` (cookies + localStorage + IndexedDB `poc_idb` + CacheStorage markers), `/read-storage` (localStorage/document.cookie/IndexedDB/CacheStorage readback), `/blocked`, `/redirect-evil`, `/redirect-local`, `/download`, `/favicon.ico`. |
| `src/control_ui.html` | Control UI at `/`: origin self-test, Login A/B, Renew A/B (hidden), Inject test token, Clear A/B, Refresh status, Cancel active; cookie tables (redacted), captured logins, diagnostics/counters, app info, request log; polls `get_status` every 1 s. |
| `src/autotest.rs` | `POC_AUTOTEST` modes: `cookie-js-http`, `cookie-persist-set`, `cookie-persist-verify`, `cookie-clear`, `cookie-rotation`, `cookie-inject`, `origin-http`, `origin-custom`, `nio-probe`, plus extras `login-capture`, `login-lifecycle`, `ui-commands`, `tray`, `devtools-hook-check`, `hold-open-check` (targeted, not in run-autotests.sh). Single JSON line to stdout, optional evidence file, exit 0/1 (persist-set exits via SIGKILL → 137). |
| `src/main.rs`, `src/account.rs`, `src/util.rs` | Wiring, window-event → login routing, autotest anti-auto-exit guard, partition rules (unit-tested), redaction, ISO-8601 UTC. |
| `build.rs`, `permissions/default.toml`, `capabilities/*.json`, `tauri.conf.json`, `dist/*`, `icons/*` | App ACL manifest (`allow-*` autogenerated), capability for `main`+`panel` remote `http://127.0.0.1:*` (`local:false`), capability for `custom` local; embedded custom-protocol assets; RGBA icons; min macOS 14.0. |
| `scripts/run-autotests.sh` | Build + `cargo test` + all modes → `evidence/`, `evidence/logs/`, `evidence/verification/logs/exit-<tag>.txt` (exit code per run); summary in `evidence/autotest-summary.txt` (regenerated by `scripts/summarize-evidence.py` with ok/total check counts). |
| `README.md` | Prerequisites, commands, autotest modes, interactive NIO login procedure, evidence, WebKit findings. |

Not built in this core build (tray icon and tray panel were added later — see `notes/build-tray.md`):
account rotation transaction, native login gateway/Black-Box acquisition, session file crypto,
automatic cross-day renewal scheduler.

## 2. Exact commands and results

> **Historical — superseded by §6 (round 3) and §7 (round 4).** The values in §2 describe round-3 runs and the round-3 binary; current values are in §7 (round 4) and `evidence/results.json` / `REPORT.md`.

```bash
cd /Users/kale/NIO-Mate-poc/poc/tauri-poc
cargo build                                   # OK, no warnings
cargo test                                    # original build: 19 passed; after §5: 33 passed; round 3: 34 passed; current round 4: 35 passed; 0 failed (evidence/cargo-test.log)
cargo build --release --features custom-protocol  # OK (original 11,366,432 B; after §5: 12,186,688 B; round 3: 13,962,864 B; current round 4: 13,977,328 B, evidence/cargo-release-build.log)
./scripts/run-autotests.sh                    # all modes; see evidence/autotest-summary.txt
```

### Unit tests (`evidence/cargo-test.log`)

Original build: `19 passed; 0 failed`. After the tray tests and §5 remediation: 33 passed; 0 failed. Round 3: 34 passed. **Current round 4: 35 passed; 0 failed** (adds `login::tests::hold_open_gate_only_visible_interactive_and_env_one`; round-3 added `classify_renewal_matches_nio_session_refresh_predicates`; the §5 additions were `capability` tests and `interactive_visible_and_hidden_renewal_never_visible`, now also asserting the `POC_OPEN_DEVTOOLS` gate):
- `fixture_parse_web_login_all_vectors` — reads `fixtures/session/vectors.json` at runtime and asserts
  all **26** `parseWebLogin` cases (exact `{token, expiresAt, userId}` or `null`).
- token length/padding boundaries, expiry & `Number()` coercion boundaries, JWT lenient decode,
  `??`/`String()` coercion, `decodeURIComponent`/`encodeURIComponent` semantics, `readLogin` domain
  matrix, `seedSiteCookie` round-trip, `JS Number→String`, production & test-origin nav guard tables,
  `qualifying_login` expiry/unchanged/domain filters, constants, partition selection (R10), token
  redaction, SHA-256 vectors, fixed UUID constants, login-cookie redaction, ISO-8601.

### Autotests (`evidence/autotest-summary.txt`)

| Tag | Result | Duration | Notes |
|---|---|---|---|
| `cookie-js-http` | PASS (26 checks, round 3) | 8.77 s | JS/HttpOnly/Secure/Strict/session cookies enumerated with all fields; B + default isolated; login-a probe: `__TAURI_INTERNALS__` object present but `ping` + `plugin:app|version` ACL-rejected (`invokeErrorFormat=detailed_window_and_capabilities` in debug), preload globals undefined; `login_webview_is_inspectable_matches_build` (debug true / release false); popup denied; 6 navs + 302 blocked; same-origin 302 allowed; download denied |
| `cookie-clear` | PASS (14 checks, round 3) | 9.93 s | A and B set cookies + localStorage + IndexedDB `poc_idb` + CacheStorage; before-clear records [Cookies, IndexedDBDatabases, FetchCache, LocalStorage]; A cleared (deleteCookie 3 + removeData 1 record → verify [0×8]); reopened A `/read-storage` shows `ls:null, idb:null, cacheKeys:[], cookie:""`; B cookies + storage intact (reopened B); default untouched |
| `cookie-rotation` | PASS (7 checks, round 3) | 9.57 s | A/B distinct values, cross-store isolation; clearing B leaves A intact |
| `cookie-inject` | PASS (9 checks, round 3) | 10.60 s | `.nio.cn` `/` Secure SameSite=Lax, httpOnly false; exact seed JSON; parse round-trip; no-expiry default now+604800 s; cleanup |
| `cookie-persist-set/verify` ×3 + delay extras | PASS ×6 (round 3) | 2.4–2.6 s / 0.3 s | exit delays 0/0/200 ms (`run1..3`) and 100/500/2000 ms (`delay100/500/2000`); cookie observed 181.1–188.8 ms after launch; process 1 terminates via **SIGKILL** (`kill(getpid(), 9)`, bash exit **137**); process 2 sees HttpOnly `poc_persist_cookie` + JS `poc_persist_js` (both real checks now); B/default empty |
| `login-capture` | PASS (12 checks, round 3) | 9.80 s | visible interactive login window introspection (`login_window_visible_introspected`: visible/key/main=true, app_is_active=true, 1200×825, styleMask 32783, policy None/2, `is_inspectable=true`, `devtools_open=false`); hidden login window introspection; Electron webPreferences equivalence (`window.webkit.messageHandlers=[]`); capture 50.0 ms after inject (250 ms poll); removed-cookie ignored (delete_call_ms 30.5) over 1200 ms; full token only in memory; `no_preload_globals` |
| `login-lifecycle` | PASS (10 checks, round 3) | 56.46 s | rotation outcome elapsed 2108.1 ms (includes ~1.2 s hidden-window introspection/timer check; inject→capture 75.8 ms; `renewal_change=rotated`); extension inject→capture 192.8 ms / elapsed 774.1 ms (`extended`); unchanged → settle 8175.6 ms (`unchanged`); timeout 1628.8 ms (`官网响应超时，请稍后重试`); cancel 595.9 ms (`已取消登录`); hidden renewal NSWindow invisible / not key or main / app inactive unchanged; active-app baseline `app_is_active=true` before/during with key window remaining main; policy None/2 with 50 ms timer 7 ticks [51,103,153,205,255,306,723] & 250 ms timer 4 ticks over ~1.21 s |
| `origin-http` | PASS (9 checks, round 3) | 0.21 s | preferred port 17659 (free in round 3; `used_preferred=true`); ping `pong`; relative fetch 200; canvas; drag; server saw `/` + `/api/ping`; §5 replaces the hardcoded `capability_port_wildcard=true` with `capability_config_wildcard_matches_bound_origin` (parsed embedded `capabilities/app.json` + glob match) and `runtime_invoke_on_bound_port_acl_accepted` (real ping + report_origin_test on bound origin + port-mode consistency) |
| `origin-http-forced-fallback` | PASS (9 checks, round 3) | 0.23 s | `POC_FORCE_PORT_FALLBACK=1`, port 62604; `used_preferred=false` asserted; `capability_config_wildcard_matches_bound_origin` + `runtime_invoke_on_bound_port_acl_accepted` both true (final pretty `evidence/origin-http.json` is this forced run in harness order; `evidence/logs/origin-http.stdout.json` is the normal run) |
| `origin-custom` | PASS (5 checks, round 3) | 0.22 s | `tauri://localhost/custom.html`, origin `tauri://localhost`; invoke/fetch/canvas/drag OK; unknown path → 500 `asset not found: api/missing`; §5 capability metadata now parsed from `capabilities/local-custom.json` |
| `ui-commands` | PASS (10 checks, round 3) | 4.31 s | `get_status` shape, `identity_paths_resolved_readonly` (dev `app_data_dir` `~/Library/Application Support/local.niomate.tauri-poc` exists=false; WKWebView root by executable name exists, by identifier absent), `inject_token` redacted readback (visible 1.78 ms), token never in responses, `clear_store`, `login_cancel` no-op, `login_start` hidden without prior → `没有可续期的会话…`, unknown account rejected, `ping`; `get_status_shape` asserts config-derived capabilities and `login_windows_in_capabilities=false` |
| `nio-probe` | PASS (status LOADED, round 3 rerun) | 20.35 s | title `NIO蔚来汽车官方网站`; 207 resources across 18 resource domains (cdn-public.nio.com 175, cstaticdun.126.net 3, palm.nio.com fm.js + profile.json, c.dun.163.com, ir-sdk.dun.163.com, necaptcha.nosdn.127.net, gateway-front-external.nio.com, sensors.nio.com, baidu/hotjar…); no-IPC invoke rejected on real origin |

Release binary smoke (`evidence/logs/release-*.stdout.json`, `is_dev=false`, round 3): `origin-http`
(PASS 9/9, 226 ms), `origin-custom` (PASS 5/5, 207 ms), `cookie-js-http` (PASS 26/26, 8672 ms;
ACL error text `Command ping not allowed by ACL`; `is_inspectable=false`).

Interactive smoke (refreshed 2026-12-24T17:35:51Z, `evidence/verification/logs/interactive-smoke.log`):
started `./target/debug/nio-mate-tauri-poc` (no `POC_AUTOTEST`); server bound preferred port 17659;
`GET /api/ping` → `{"ok":true,"pong":true,...}`; `GET /` → 200, 21,638 bytes (control UI with
Login A/B buttons); `/panel.html` → 200, 5,007 bytes; `/api/panel` → 200, 364 bytes; process
terminated with SIGTERM (exit 143), no leftover process. Interactive UI buttons were not clicked by
automation; the launcher paths are covered by `login-capture` / `login-lifecycle` and the command
layer by `ui-commands`.

## 3. Findings, deviations and open items (honest record)

> **Historical — superseded by §6 (round 3) and §7 (round 4).** Current findings/values are in §7; this section is kept as the original record.

1. **Login HTTP status not observable.** Tauri 2.13's `on_page_load` gives only `Started`/`Finished`
   (no status code); the Electron `did-navigate status >= 400` error path is not ported. Load
   failures end at the deadline. `nio-probe` additionally found
   `PerformanceNavigationTiming.responseStatus` unavailable (`null`) on this WebKit.
2. **Observation method = 250 ms polling** of `WKHTTPCookieStore.getAllCookies` (not the observer).
   The observer exists and was verified in the scout (`notes/tauri-api.md` §5.6) but reports no
   per-cookie cause/removed flag; polling gives full snapshots for the `readLogin` + expiry +
   unchanged filters. Documented in `src/login.rs` and README §6.
3. **Custom-store lifecycle (macOS 27 WebKit, discovered during tests):**
   - Destroying the last webview of a store tears the store session down asynchronously (~100 ms)
     and reloads cookies (~1–2 s) during which `getAllCookies` is transiently empty; cookies are
     not lost. `destroy()` returns before teardown.
   - Clearing during/just after that reload can be undone: stale in-memory cookies reappear
     ~0.2–0.6 s after `removeData` even though `Cookies.binarycookies` is deleted. Fix: delete via
     `deleteCookie` before `removeData`, then verify 8 consecutive empty reads (1.6 s) and delete
     anything reappearing (`clear_store_sync`). Without this, `login-lifecycle` settle returned the
     previous sub-test's cookie value.
   - `setCookie` with no webview attached to the store becomes visible after ~2 s (flush/reload);
     `inject_token` polls for readback (up to 8 s). With a webview open, writes are seen within the
     250 ms poll.
   - Tests therefore wait for window teardown + reload before clearing (`settle_after_destroy`,
     `wait_store_reload`).
4. **No-IPC result (truthful O4 wording, updated in §5).** Tauri/wry injects
   `window.__TAURI_INTERNALS__` (object with an `invoke` function) into every webview, so it is
   present in `login-a`/`login-b`; `WKUserContentController` reports 9 Tauri bootstrap user scripts.
   All business IPC is still ACL-rejected: `invoke('ping')` and `plugin:app|version` fail in debug
   with `ping not allowed on window "login-a", webview "login-a", URL: ... allowed on: [windows:
   "custom", URL: local], [windows: "main", "panel", URL: http://127.0.0.1:*]` and in release with
   `Command ping not allowed by ACL`. `window.__TAURI__`, `window.nioAccount`, `window.nioTray`,
   and Electron preload globals (`require`, `process`, `module`, `exports`, `Buffer`, `__dirname`,
   `__filename`) are `undefined`; the POC adds no initialization script. Verified on synthetic
   loopback origin (debug + release) and on real `https://www.nio.cn/` (earlier run).
5. **Synthetic nav-guard tests use a loopback test-origin override.** Production predicate
   (`https` + `(^|\.)nio\.(cn|com)$`) is unit-tested against the Electron allowed/blocked examples
   and used at runtime by `nio-probe`; the synthetic tests verify that the guard blocks 6
   disallowed navigations (incl. a 302 to `https://evil.com`) and allows a same-origin 302.
6. **Port 17659 / capability.** During the original and round-1 runs 17659 was occupied by
   NIO-Dash, so `origin-http` bound random fallback ports. In round 3, 17659 was free: the normal
   run bound the preferred port **17659** (`used_preferred=true`) and the forced-fallback run bound
   **62604**; `tray` and the interactive smoke also used 17659. The compile-time capability
   `http://127.0.0.1:*` matched the bound origin. As of §5 `capability_port_wildcard` is no longer a
   hardcoded `true`: the evidence computes (a) embedded `capabilities/app.json` windows/local/remote
   wildcard + glob match against the bound origin and (b) real `invoke('ping')` +
   `report_origin_test` acceptance on the bound origin with port-mode consistency. The preferred-port
   path is now exercised; the exact-origin alternative (`add_capability`) remains documented only
   (README §5, ADR 0009). Round 4 executed the busy-port trigger: a dummy listener held 17659, `origin-http` without `POC_FORCE_PORT_FALLBACK` bound random port 63737 (`used_preferred=false`, 9/9); see §7.
7. **Custom protocol behavior:** `location.origin` is `tauri://localhost`; unknown path fetch
   returns **500 `asset not found: api/missing`** (no SPA fallback observed here, unlike the
   scout's note). Relative fetch/canvas/drag/invoke all work.
8. **`on_download` deny logs** `Download failed with error: cancelled` on stderr from wry; counter
   `download_denied` = 1. `permission_denied` counter stayed 0 because no media-capture request
   was triggered (to avoid OS prompts); the `on_permission_request → Deny` handler is registered
   on every login window.
9. **`about:blank` navigations are rejected** by the strict guard (`nio-probe`: `nav_blocked=2`,
   `last_blocked_url="about:blank"`); the main `https://www.nio.cn/` document loaded and rendered.
10. **`nio-probe` status semantics:** `didFinishNavigation` did not fire within 20 s on the heavy
    homepage (200+ resources; `readyState: interactive`), and `responseStatus` was unavailable, so
    `LOADED` is based on the rendered document (title/body/html/resources). `BLOCKED` is recorded
    when no response/rendered content exists; `HTTP_ERROR` when `responseStatus >= 400` is
    available. The probe exits 1 on `BLOCKED`/`HTTP_ERROR` by design.
11. **Third-party hosts observed on the live page** (for G2/P2 inventory): `cdn-public.nio.com`,
    `cdn-public-stg.nio.com`, `www.nio.cn`, `www.nio.com`, `palm.nio.com`,
    `gateway-front-external.nio.com`, `sensors.nio.com`, `cstaticdun.126.net`, `c.dun.163.com`,
    `ir-sdk.dun.163.com`, `necaptcha.nosdn.127.net`, `hm.baidu.com`, `fclog.baidu.com`,
    `fxgate.baidu.com`, `sp0.baidu.com`, `zz.bdstatic.com`, `script.hotjar.com`,
    `static.hotjar.com`. UA observed:
    `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)`.
    Whether NetEase captcha / Tongdun Black-Box are *accepted* by NIO servers is only decidable by
    a real interactive login (not run here).
12. **Interactive UI buttons** were not clicked by automation; the control UI itself was verified by
    the page's own origin self-test (`origin-http`) and command-layer test (`ui-commands`).
13. **Plain cargo only:** no `.app` bundle, Info.plist, signing, or notarization. Unbundled store
    path is `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<uuid>/`. Round 3 measures the
    unbundled dev paths read-only through `get_status.app.identity_paths`: `app_data_dir` =
    `app_local_data_dir` = `app_config_dir` = `~/Library/Application Support/local.niomate.tauri-poc`
    (exists=false), `app_cache_dir` = `~/Library/Caches/local.niomate.tauri-poc` (exists=false),
    `app_log_dir` = `~/Library/Logs/local.niomate.tauri-poc` (exists=false); packaged `.app` and
    final identifier `local.niomate.app` are still unmeasured (D5 FAIL).
14. **Open items for the next phase:** account rotation transaction (R3/R4/R8), native login gateway
    + Black-Box (A5–A7), session crypto, real login acceptance (A1–A4/P1–P5 live gates; R7 is FAIL —
    no auto-renew scheduler exists, so it is not a user-testable gate; S4 is FAIL — no sidecar
    provider), packaging/signing; tray/panel were added in `notes/build-tray.md`.

## 4. Evidence index

- `evidence/results.json` — verification baseline (`nio-mate-tauri-poc-verification-results-v1`);
  `REPORT.md` and `notes/desktop-spec.md` hold the reconciled matrix (PASS 19 / PENDING_USER 9 /
  FAIL 42 / BLOCKED 0, 70 rows).
- `evidence/autotest-summary.txt` — summary rebuilt from the latest per-mode evidence files by
  `scripts/summarize-evidence.py` (not a single `run-autotests.sh` execution; each line carries the
  run's UTC `started_ms`).
- `evidence/cargo-build.log` (Finished dev in 5.32s), `evidence/cargo-test.log` (35 passed), `evidence/cargo-release-build.log` (Finished release in 14.66s) — full build output with timing is saved.
- `evidence/<mode>.json` — final pretty JSON per mode (`cookie-js-http`, `cookie-clear`,
  `cookie-rotation`, `cookie-inject`, `cookie-persist-set`, `cookie-persist-verify`,
  `login-capture`, `login-lifecycle`, `origin-http`, `origin-custom`, `ui-commands`, `tray`,
  `nio-probe`).
- `evidence/logs/` — per-run stdout/stderr, persistence iteration/delay copies, preferred/forced/busy-port
  origin runs, release-binary smoke results (`release-*.stdout.json`), and
  `cookie-persist-exit-status.txt` (real UTC timestamps + exit 137/0).
- `evidence/verification/` — refreshed `commands-*.tsv` command indexes, `logs/environment.log`
  (post-remediation snapshot), `logs/cargo-*.log` (copies of current logs), `logs/exit-*.txt`,
  `logs/git-state*.log`, release smoke evidence, sidecar rerun, and regenerated tray crop.
- `scripts/crop-tray-screenshots.sh` — reproduces `evidence/tray-panel-crop.png`,
  `evidence/tray-menu-crop.png` and `evidence/verification/tray-panel-autotest-crop.png` from the
  full-screen captures with built-in `sips`.


---

## 5. Review round 1 code remediation (historical — superseded by §6 and §7)

> **Historical — superseded by §6 (round 3) and §7 (round 4).** The values in §5 describe the round-1 binary and round-1 runs (e.g. 33 tests, 25/25 checks, `show=false` introspection, "not re-run" notes). They are kept only as a record of what round 1 changed; do not use them as current evidence. Current values are in §7 (round 4) and `evidence/results.json` / `REPORT.md`.

After the round-1 reviews (`result-7.json` critic, `result-8.json` verifier), the code-level
honesty/robustness items were addressed and the affected modes were re-run on 2026-12-24 (UTC
timestamps are in each JSON `started_ms` and in `evidence/logs/cookie-persist-exit-status.txt`).
T2 full-screen visual and T12 Electron comparison were intentionally not touched.

### 5.1 What changed

| Finding | Change | Code locations |
|---|---|---|
| A. origin-http `capability_port_wildcard` hardcoded | Removed the literal-`true` check. New `capability.rs` embeds `capabilities/app.json` + `capabilities/local-custom.json` via `include_str!` (same files `tauri-build` embeds) and parses windows/local/remote URLs; `url_pattern_matches` evaluates the glob. `mode_origin_http` now computes `capability_config_wildcard_matches_bound_origin` (config + bound origin + main/panel present, login absent) and `runtime_invoke_on_bound_port_acl_accepted` (ping `pong`, page origin/href on bound origin, `report_origin_test` payload received, port-mode consistency; forced fallback requires `used_preferred=false`). Status snapshot capabilities and origin-custom/tray/ui-commands capability metadata are also config-derived. | `src/capability.rs` (new), `src/autotest.rs` (`mode_origin_http`, `mode_origin_custom`, `mode_ui_commands`, `mode_tray`), `src/state.rs` (`status_snapshot`), `src/main.rs` |
| B. R2 used `std::process::exit(0)` | `cookie-persist-set` now terminates with a real **SIGKILL** (`extern "C" kill(getpid(), 9)`) immediately after emitting evidence; shell records exit `137` (128+9). Evidence `exit_method` string updated; `self_pid` recorded; harness comment updated. Also converted `persist_js_cookie_persisted_info` (hardcoded `true`) into a real computed check `persist_js_cookie_persisted`. | `src/autotest.rs` (`start`, `mode_cookie_persist_set`, `mode_cookie_persist_verify`), `scripts/run-autotests.sh` |
| C. L6 no removed-cookie test | Added `cookie::delete_cookie_named_sync` (`WKHTTPCookieStore.deleteCookie`) and a deterministic login-capture scenario: inject `nio-account-info` (valid), confirm enumeration, delete it out-of-band, confirm absence before launch, launch interactive `login-a`, wait 1200 ms (>4×250 ms poll) — window remains open, login active, no outcome/history/saved login, cookie absent during polling; then the normal live injection still captures. Added empty-snapshot assertions to `qualifying_login` unit test. | `src/cookie.rs`, `src/autotest.rs` (`mode_login_capture`), `src/login.rs` tests |
| D. T1 `window_options` hardcoded literal | Added runtime NSWindow introspection (`read_window_state`: title, frame points, scale, level, collection behavior, hasShadow, isOpaque, alphaValue, backgroundColor alpha, hidesOnDeactivate, movable, styleMask raw + flags, visible/key/main/miniaturized) and WKWebView configuration probe (`WKPreferences.inactiveSchedulingPolicy`, `drawsBackground` KVC, user script count). `window_options` is now built from runtime values; builder-only fields are separated and labeled. New check `window_options_runtime_introspected`. | `src/tray.rs` (`NativeWindowState`, `NativePanelInfo`, `inspect_window_state`), `src/webview_util.rs` (`webview_config_probe`), `src/autotest.rs` (`mode_tray`), `Cargo.toml` (features `NSColor`, `WKPreferences`, `WKUserContentController`, `WKUserScript`) |
| E. Hidden-renewal non-visibility/focus-steal + background_throttling | `login-lifecycle` hidden renewal now introspects the live `login-a` NSWindow + `NSApplication` `keyWindow`/`mainWindow`/`isActive` before vs during, asserts not visible/not key/not main/not miniaturized and `isActive` unchanged; reads `WKPreferences.inactiveSchedulingPolicy` (expects None/2 for `background_throttling(Disabled)`); runs 50 ms and 250 ms JS timers in the hidden window for ~1.2 s (7 ticks at ~[52,103,153,205,256,308,600] ms; 4 ticks at 250 ms) to show timers keep running (not suspended) while recording that WebKit still slows hidden-view cadence. | `src/tray.rs` (`inspect_focus_state`, `inspect_app_activation`), `src/webview_util.rs`, `src/autotest.rs` (`mode_login_lifecycle`) |
| F. O4 wording | `ui-commands` does not and cannot probe a login window offline; login probes live in `cookie-js-http` and `login-capture`, both strengthened. `no_ipc_in_login_window` now asserts `__TAURI_INTERNALS__` object + invoke function ARE present, both `ping` and `plugin:app|version` are ACL-rejected (accepts debug `not allowed on window "login-a"` or release `Command ... not allowed by ACL`, recording `invokeErrorFormat`), shims absent, metadata `currentWindow=login-a`; added `no_preload_globals`; `NO_IPC_PROBE_BODY` records `preloadGlobals`. | `src/autotest.rs`, `src/webview_util.rs` |
| G. Other code-level honesty | L1 runtime login-window introspection (`login_window_options_introspected`: NSWindow 1200×825, title, style mask Titled/Closable/Miniaturizable/Resizable + FullSizeContentView, `LoginConfig::visible_and_focused()` unit-tested), `persist_js_cookie_persisted` real check, config-derived status capabilities, `user_scripts_count` recorded truthfully (observed 9 Tauri-injected scripts — not asserted 0), unit tests added (33 total). | `src/login.rs`, `src/tray.rs`, `src/state.rs`, `src/capability.rs`, `src/autotest.rs` |

### 5.2 Commands run (round-1 final binary, 2026-12-24 10:28–10:30Z; round-3 values in §6)

```bash
cd /Users/kale/NIO-Mate-poc/poc/tauri-poc
cargo build                                                    # exit 0 -> evidence/cargo-build.log
cargo test                                                     # round-1 exit 0, 33 passed; round 3: 34 passed; round 4: 35 passed -> evidence/cargo-test.log
cargo build --release --features custom-protocol               # exit 0 -> evidence/cargo-release-build.log
# round-1 binaries: debug 27,620,992 B / release 12,186,688 B; round-3: 33,290,384 / 13,962,864 B; round-4: debug 33,378,512 B / release 13,977,328 B
POC_AUTOTEST=cookie-js-http POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_AUTOTEST=ui-commands POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_AUTOTEST=origin-http POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_FORCE_PORT_FALLBACK=1 POC_AUTOTEST=origin-http POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_AUTOTEST=origin-custom POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_AUTOTEST=login-capture POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_AUTOTEST=login-lifecycle POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
POC_AUTOTEST=tray POC_EVIDENCE_DIR="$PWD/evidence" POC_TRAY_SCREENSHOT="$PWD/evidence/tray-panel-autotest.png" ./target/debug/nio-mate-tauri-poc
# persistence: delays 100/500/2000 then harness run1..3 (0/0/200 ms), each set -> verify after sleep 1
# release smoke: origin-http, origin-custom, cookie-js-http with target/release/nio-mate-tauri-poc
```

All stdout/stderr went to the harness-named files under `evidence/logs/` (e.g.
`cookie-js-http.stdout.json`, `origin-http-forced-fallback.stdout.json`,
`login-capture.stdout.json`, `tray.stdout.json`, `release-*.stdout.json`) and pretty output to
`evidence/<mode>.json`. `evidence/logs/cookie-persist-exit-status.txt` records every persistence
run's UTC time and exit code. `evidence/verification/logs/exit-cookie-persist-{set,verify}.*.txt`
were updated to match the new runs (`set`=137, `verify`=0). The code stage did not edit
`evidence/verification/commands-*.tsv` (they still held pre-remediation counts/exit codes); the
following docs stage regenerated them from the current evidence logs (`commands-autotest.tsv` 18
suite invocations, `commands-autotest-extra.tsv` 3 delay pairs, `commands-release.tsv` 3 runs).

### 5.3 Round-1 results and key values (historical; round-3 values in §6, round-4 values in §7)

| Mode | Result | Key values | Evidence |
|---|---|---|---|
| `cookie-js-http` | PASS 25/25, 8.87 s | login-a `internals=object`, `invokeFn=function`, `invokeOk=false`, `invokeErrorFormat=detailed_window_and_capabilities`, `appVersionOk=false`, `nioAccount/nioTray/globalTauri=undefined`; preload globals all undefined; user scripts 9 (Tauri bootstrap) | `evidence/cookie-js-http.json`, `evidence/logs/cookie-js-http.stdout.json` |
| `ui-commands` | PASS 9/9, 4.19 s | `status_capabilities_ok=true`; capabilities = `["local-http-main-panel (windows: main,panel; local:false; remote http://127.0.0.1:*)", "local-custom-protocol (windows: custom; local:true)"]` | `evidence/ui-commands.json` |
| `origin-http` (normal) | PASS 9/9, 0.21 s | port 55683, `used_preferred=false`, `origin_matches_remote_wildcard=true`, `matched_patterns=["http://127.0.0.1:*"]`, `port_mode_ok=true`, `report_origin_test_received=true` | `evidence/logs/origin-http.stdout.json` |
| `origin-http` (forced) | PASS 9/9, 0.20 s | port 55687, `forced_fallback_env="1"`, `used_preferred=false`, both new checks true | `evidence/origin-http.json`, `evidence/logs/origin-http-forced-fallback.stdout.json` |
| `origin-custom` | PASS 5/5, 0.22 s | config capability `local-custom-protocol (windows: custom; local:true; remote [])` | `evidence/origin-custom.json` |
| `login-capture` | PASS 10/10, 8.95 s | native login window 1200×825, title `蔚来官网登录 · www.nio.cn`, styleMask 32783 (`Titled|Closable|Miniaturizable|Resizable|FullSizeContentView`), `is_opaque=true`, `inactive_scheduling_policy=2 (none)`, `draws_background_kvc=null`, `user_scripts_count=9`; removed cookie: injected, present, deleted_count 1 (delete call 30.4 ms), absent before launch and during polling, waited 1200 ms, window open, login active, no outcome, saved absent; live capture 60.7 ms after inject; `no_preload_globals=true` | `evidence/login-capture.json` |
| `login-lifecycle` | PASS 7/7, 38.75 s | hidden renewal window: 1200×825, visible=false, key=false, main=false, miniaturized=false, is_opaque=true; focus keys false; app active false before & during (unchanged); policy raw 2 (none); 50 ms timer ticks=7 at [52,103,153,205,256,308,600] ms, 250 ms timer ticks=4; rotation outcome 2087.7 ms (inject→capture 57.8 ms, before settle), settle 8245.8 ms, timeout 1509.3 ms, cancel 550.8 ms | `evidence/login-lifecycle.json` |
| `cookie-persist-set/verify` | PASS 2/2 & 4/4 ×6 pairs | set exit 137 (SIGKILL) for delays 0/0/200/100/500/2000 ms; cookie observed 184.4–192.4 ms after launch; verify reads HttpOnly `poc_persist_cookie` + JS `poc_persist_js`; B/default isolated | `evidence/cookie-persist-set.json`, `evidence/cookie-persist-verify.json`, `evidence/logs/cookie-persist-*.{run,delay}*`, `evidence/logs/cookie-persist-exit-status.txt` |
| `tray` | PASS 28/28, 3.17 s | see `notes/build-tray.md` §8 (current; §7 historical) | `evidence/tray.json` |
| release smoke | PASS 9/9, 5/5, 25/25 (`is_dev=false`) | release ACL rejection text `Command ping not allowed by ACL` (`invokeErrorFormat=generic_command_not_allowed_by_acl`) | `evidence/logs/release-*.stdout.json`, `evidence/verification/release-evidence/*.json` |

### 5.4 Residual caveats (record honestly; do not overclaim)

- **C/L6**: the POC still observes cookies by 250 ms snapshot polling, not
  `WKHTTPCookieStoreObserver`; there is no per-cookie "removed" event. The new runtime test proves a
  cookie removed out-of-band before polling is ignored (not captured, no outcome) and the
  `qualifying_login` unit test asserts an empty snapshot never qualifies. It does not observe a
  removal event mid-poll; matrix wording should keep the polling deviation.
- **E**: the autotest process has no visible window and `NSApp.isActive=false` before and during the
  hidden renewal window; key/main/visible checks are valid, but focus-steal while the app is active
  from the tray is not separately exercised. The 50 ms timer cadence is ~51 ms for 6 ticks then
  pauses (recorded tick times); hidden-view timer slowing is recorded, not hidden.
- **L1 (historical round-1 text — corrected in §6/§7)**: round 1 introspected only a hidden (`show=false`) login window. Round 3 added a **visible** interactive login window introspection (`login_window_visible_introspected`, `show=true`, the production `login_start` path) alongside the hidden window; round 4 refreshed that log (`login-capture` 12/12). `sandbox`/`contextIsolation`/`nodeIntegration` are Electron flags; WKWebView correspondence recorded via preload-globals probe + `user_scripts_count=9` (Tauri bootstrap scripts; POC adds none) + no `nioAccount`/`nioTray`/`__TAURI__`.
- **T1**: `rounded_corners` remains not configured; `no_white_flash_on_show` is still not asserted
  by static introspection (T12 scope). `skip_taskbar` is a macOS no-op.
- **Release vs debug ACL error text** differs (see F); both are ACL rejections and checks accept
  both formats.
- **Re-run status (historical round-1 text — corrected in §6/§7)**: round 1 did not re-run `nio-probe`, `cookie-clear`, `cookie-rotation` or `cookie-inject` (their 06:50–06:52 UTC evidence was retained then). **Round 3 re-ran all 13 modes** (including these four) at 17:29–17:34Z; **round 4 refreshed** cookie-js-http, login-capture, login-lifecycle, ui-commands, release smoke and added the targeted runs, while cookie-clear, cookie-rotation, cookie-inject, the 6 persistence pairs, origin-http preferred/forced, origin-custom, tray and nio-probe are retained round-3 logs (retained modes' code paths and core modules unchanged; round 4 changed src/autotest.rs, src/login.rs, src/state.rs, src/control_ui.html). See §6, §7 and `evidence/autotest-summary.txt`.
- `/Users/kale/NIO-Mate` and `/Users/kale/NIO-Dash` were never modified; no git commit/push/checkout/
  stash was run.

### 5.5 Matrix rows updated by reconciliation (code-stage checklist)

L1 (runtime window introspection + preload globals + backgroundThrottling runtime + user scripts
note), L6 (removed-cookie runtime assertion + polling caveat), L7 (removed-cookie note), R2 (SIGKILL
exit 137, six delay pairs, JS cookie check rename), R6 (hidden window not visible/focused +
background_throttling), O2/O3 (config-derived capability checks), O4 (truthful wording: internals
present, all business IPC ACL-rejected, debug vs release messages), T1 (runtime `window_options`),
T5 unchanged, T2/T12 untouched (classification only). Evidence paths/references that mention
`capability_port_wildcard`, `persist_js_cookie_persisted_info`, `8/8 origin-http`, `27/27 tray`,
outdated `login-capture`/`login-lifecycle` counts were refreshed: reconciliation updated
`evidence/results.json` / `REPORT.md` / `notes/desktop-spec.md`, and the docs stage refreshed the
remaining README/notes/verification artifacts.


---

## 6. Round-3 rebuild and full rerun (2026-12-24 17:29–17:36Z; binaries built 2026-12-25 01:29 local)

Supersedes the stale "current" values in §2–§5 above; round-4 values in §7 supersede round-3 values where logs were refreshed. `evidence/results.json` / `REPORT.md` are authoritative.

- **Toolchain**: rustc/cargo 1.100.1 (Homebrew); `Cargo.toml` `rust-version = "1.95"`; WebKit
  22625.1.29.11.27; Safari 27.0; macOS 27.0 (26A428) arm64. `evidence/verification/logs/environment.log`
  refreshed 2026-12-24T17:36:54Z.
- **Source changes since round 1**: `state.rs` (`LoginOutcome.renewal_change`, `app_identity_paths`),
  `login.rs` (`classify_renewal` + unit test, `POC_OPEN_DEVTOOLS` gate + `devtools_hook_requested`),
  `webview_util.rs` (`is_inspectable`, `window.webkit` probe; the unused KVC override helper was
  removed), `tray.rs` (`activate_app`), `server.rs` (IndexedDB/CacheStorage markers + read-storage),
  `autotest.rs` (new checks; UTF-8 probe; cookie-persist-set blocks until SIGKILL instead of
  `abort()`), `Cargo.toml` (`rust-version`), `scripts/run-autotests.sh` (writes exit files),
  `scripts/summarize-evidence.py` (ok/total counts), `scripts/crop-tray-screenshots.sh` (autotest
  crop offset x=2451 for panel bounds (2541,36)).
- **Build**: `cargo build` → debug `33,290,384 B` (2026-12-25 01:29:17);
  `cargo build --release --features custom-protocol` → release `13,962,864 B` (01:29:33);
  `cargo test` → **34 passed; 0 failed**.
- **Full rerun on the current binaries (13 modes, 18 suite invocations, 6 persistence pairs)**:
  cookie-js-http 26/26 (8773 ms, port 17659), cookie-clear 14/14 (9932 ms), cookie-rotation 7/7
  (9565 ms), cookie-inject 9/9 (10596 ms), cookie-persist set/verify ×6 (set exit 137, verify 0;
  observed 181.1–188.8 ms), login-capture 12/12 (9804 ms), login-lifecycle 10/10 (56464 ms),
  origin-http 9/9 (209 ms, preferred port 17659), forced fallback 9/9 (232 ms, port 62604),
  origin-custom 5/5 (215 ms), ui-commands 10/10 (4313 ms), tray 28/28 (3189 ms; screenshot
  7,438,172 B; panel at (2541,36); focus-hide 15.5 ms), nio-probe 2/2 (20349 ms, LOADED, 207
  resources / 18 domains). Release smoke: 9/9, 5/5, 26/26 (`is_inspectable=false`).
- **Extra checks**: `POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=login-capture` → `devtools_open=true`
  (`evidence/verification/logs/devtools-hook-check.stdout.json`; normal run false); interactive
  route smoke on port 17659 (200 for `/`, `/panel.html`, `/api/panel`, `/api/ping`; SIGTERM exit
  143; `evidence/verification/logs/interactive-smoke.log`); crop regenerated to 292,041 B (520×540).
- **TLS baseline (appended 2026-12-24T18:20:03Z)**: the 8-host `openssl s_client` check from
  REPORT §6.3 was re-run and saved to `evidence/verification/logs/tls-baseline.log` (8/8 hosts
  `Verify return code: 0 (ok)`; `palm.nio.com/static/fm.js` `http=200 ssl_verify=0`) and appended
  to `environment.log`; `results.json.environment.tls_baseline` records the same output.
- **Docs/evidence refreshed**: `evidence/results.json` (18:20:03Z), `REPORT.md`, `README.md`,
  `evidence/autotest-summary.txt`, `evidence/verification/commands-*.tsv`, `environment.log`,
  `cargo-*.log`, `exit-*.txt`, `notes/build-core.md` (this §6), `notes/build-tray.md`,
  `notes/sidecar-budget.md`, `notes/desktop-spec.md` §7.2, ADRs 0008–0012, new ADR 0013 (F1
  degradation, Proposed).
- **Residual caveats unchanged**: 250 ms polling (not observer), R6 account-level strings /
  `lastRenewedAt` still unimplemented (controller labels only), R7 no scheduler (FAIL), R9 real token
  injection / Safari Develop attachment unverified (PENDING_USER; built-in Inspector hook verified),
  D4/D5 packaged `.app` / Electron userData / F7 unmeasured (FAIL), F1 click callbacks unimplemented
  (FAIL/DEFERRED; ADR 0013 Proposed), sidecar evidence pre-remediation (sidecar/ untouched).

---

## 7. Round-4 code/evidence stage and docs reconciliation (2026-12-24 20:50–21:20Z; binaries built 2026-12-24T21:13:40Z / 21:13:55Z)

Authoritative current values; supersedes §6 where logs were refreshed. `evidence/results.json` / `REPORT.md` are authoritative.

- **Toolchain**: rustc/cargo 1.100.1 (Homebrew); `Cargo.toml` `rust-version = "1.95"`; WebKit 22625.1.29.11.27; Safari 27.0; macOS 27.0 (26A428) arm64. `evidence/verification/logs/environment.log` refreshed `2026-12-25T03:09:36Z`.
- **Source changes**: `src/login.rs` (debug-only `POC_HOLD_OPEN=1` hold-open hook: `hold_open_requested(cfg, env) = cfg.visible_and_focused() && env == Some("1")`, `hold_open_env_value()` compiled out in release, window held open after cookie capture; unit test `hold_open_gate_only_visible_interactive_and_env_one`), `src/state.rs` (`ActiveLogin.hold_open` / `capture_held`), `src/control_ui.html` (active-login hold-open status text), `src/autotest.rs` (targeted `hold-open-check` mode: debug 6 checks, release 3 checks), `scripts/summarize-evidence.py` (`cargo_finished_line`). No change to capabilities, ACL, navigation guards, permission handlers, `build.rs`, `Cargo.toml`, `src/server.rs`, `src/commands.rs`, `src/cookie.rs`, `src/tray.rs`, `src/webview_util.rs`, `src/parse_web_login.rs`, `src/account.rs`, `src/capability.rs`, `src/main.rs`.
- **Build / tests (full logs saved)**: `cargo build` → `Finished dev profile in 5.32s` (real 5.36s), debug binary **33,378,512 B** @ 2026-12-24T21:13:40Z; `cargo build --release --features custom-protocol` → `Finished release profile in 14.66s` (real 14.68s), release binary **13,977,328 B** @ 2026-12-24T21:13:55Z; `cargo test` → **35 passed; 0 failed** (real 3.63s). Logs: `evidence/cargo-build.log`, `evidence/cargo-release-build.log`, `evidence/cargo-test.log` (+ copies in `evidence/verification/logs/`). Source mtimes (UTC): `src/state.rs` 2026-12-24T20:50:36Z, `src/control_ui.html` 20:53:20Z, `src/autotest.rs` 20:58:41Z, `src/login.rs` 21:13:20Z (all predate the binaries; `scripts/summarize-evidence.py` is not compiled into the binary).
- **O3 busy-port fallback (new)**: dummy TCP listener on `127.0.0.1:17659` (PID 50051) + `origin-http` with `POC_FORCE_PORT_FALLBACK` unset → server bound random port **63737**, `used_preferred=false`, `forced_fallback_env=null`, **9/9** checks pass, exit 0 (`evidence/logs/origin-http-busy-fallback.stdout.json`, `evidence/verification/logs/origin-http-busy-fallback.json, origin-http-busy-fallback-listener.log, origin-http-busy-fallback-listener.out`, `exit-origin-http-busy-fallback.txt`). Listener killed; lsof rc 1 before/after. Preferred 17659 and forced 62604 logs retained from round 3.
- **R9 hold-open route (new)**: `POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1` → `hold-open-check` debug **6/6** (`hold_open=true`, `devtools_open=true`, capture_held 60.0 ms, window still open 1500 ms after capture, no business IPC while held, manual close finalizes `cookie-change` ok=true in 62.4 ms, full token in memory only), release **3/3** (both env vars set: compiled out, `devtools_open=false`, `is_inspectable=false`, auto-closes 62.2 ms), `login-lifecycle` with both env vars **10/10** (hidden renewal unaffected). Normal `login-capture` **12/12** (auto-close 56.6 ms, `window_closed=true`); `devtools-hook-check` **12/12** (`devtools_open=true`, auto-close 65.2 ms). R9 stays **PENDING_USER** (no real token used).
- **Refreshed suite runs on round-4 binaries**: cookie-js-http 26/26 (8746 ms), login-capture 12/12 (9936 ms), login-lifecycle 10/10 (56927 ms; rotation inject→capture 89.8 ms / elapsed 2106.2 ms; extension 198.8 ms / 784.4 ms; unchanged settle 8161.9 ms; timeout 1684.4 ms; cancel 593.8 ms), ui-commands 10/10 (4228 ms; inject visible 2.80 ms), release smoke 9/9 (214 ms) / 5/5 (199 ms) / 26/26 (8698 ms).
- **Retained round-3 evidence (not re-run in round 4; retained modes' code paths and core modules unchanged — round 4 changed src/autotest.rs [new hold-open-check mode], src/login.rs [POC_HOLD_OPEN gate], src/state.rs and src/control_ui.html)**: cookie-clear 14/14, cookie-rotation 7/7, cookie-inject 9/9, cookie-persist-set/verify ×6, origin-http preferred 17659 9/9, origin-http forced 62604 9/9, origin-custom 5/5, tray 28/28, nio-probe 2/2, interactive smoke, TLS baseline (18:20:03Z). Their timestamps (17:29–18:20Z) predate the round-4 binaries; docs state this explicitly.
- **Sidecar**: unchanged; raw JSON acceptance fields annotated to S4 FAIL (`acceptance_annotation`; original `PENDING_USER` values preserved; raw measurements unchanged).
- **Matrix**: 70 rows — PASS 19 / PENDING_USER 9 / FAIL 42 / BLOCKED 0 (2026-12-25 interactive gate backfill: A1/L2/P3/L7/R1/R9 PASS). O3 PASS (busy-port trigger executed); R9 PASS after changing the injected cookie field from `token` to `access_token` (site showed 我的账号 and refreshed nio-account-info); see evidence/interactive/.
