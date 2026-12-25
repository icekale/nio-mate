# Tauri v2 macOS API Scout — Implementation Guide (NIO Mate Phase 2 POC)

> Scout date: 2026-12-24
> Machine: macOS 27.0 (build 26A428), arm64, Rust 1.95.0 (Homebrew), no Tauri CLI installed, no Xcode (Command Line Tools only).
> Worktree: `/Users/kale/NIO-Mate-poc` (branch `feat/tauri-poc`). Probe projects: `/tmp/tauri-probe` (full) and `/tmp/tauri-minimal` (minimal).
> Related contracts: `docs/rust-tauri-migration-plan.md` §3.4, §3.6, §7.1, §7.3; `docs/contracts/desktop-ipc.md` §4–§7.

## Verification legend

- **[C]** — verified by compiling in `/tmp/tauri-probe` (exact snippet compiled with Rust 1.95.0 on macOS 27.0).
- **[R]** — verified at runtime by launching the probe app (hidden windows unless noted) and observing logs/server reports.
- **[S]** — read from crate source in `~/.cargo/registry/src/...` (not executed).
- **[D]** — from docs/crates.io metadata only.
- **[ ]** — not verified; treat as an open question for Phase 2.

**Do not treat any `[S]` or `[ ]` item as proven by the POC.** Everything else below was compiled and, where marked `[R]`, observed on this machine.

---

## 0. TL;DR for implementers

| Topic | Decision / finding | Evidence |
|---|---|---|
| Tauri version | `tauri = 2.13.1`, `tauri-build = 2.8.1`, `wry = 0.58.2`, `tao = 0.38.0`. Latest prerelease is `3.0.0-alpha.7` — ignore. | [D] crates.io |
| Plain cargo build | Works with no Tauri CLI: `cargo build` (dev) and `cargo build --release --features custom-protocol` (production-like). No bundling/signing/Info.plist is produced. | [C][R] |
| `macOSPrivateApi` | Runtime no-op since Tauri 2.12.1, but `tauri-build` **still requires** the `macos-private-api` Cargo feature when `app.macOSPrivateApi: true`. Keep both, or set config `false`. | [C][S] |
| Icons | `generate_context!` on macOS **always** needs an RGBA PNG (`icons/icon.png` by default). Missing/non-RGBA PNG panics at compile time. | [C][S] |
| `frontendDist` | Directory must exist at compile time; assets are embedded at macro expansion unless `devUrl` is set. | [C][S] |
| Data store isolation | `WebviewWindowBuilder::profile_identifier([u8;16])` (preferred; `data_store_identifier` deprecated since 2.13.0). Requires **macOS 14+**; on <14 wry silently falls back to `defaultDataStore`. Persists across launches. | [C][R][S] |
| WKWebView access | `with_webview` is **queued asynchronously** on the main thread and returns immediately; closure runs on main thread; `PlatformWebview::inner()` → `*mut WKWebView`, `ns_window()` → `*mut NSWindow`. | [C][R][S] |
| Cookies | `objc2` + `objc2-web-kit` `WKHTTPCookieStore` works: `getAllCookies`, `setCookie`, `deleteCookie`, observer (`WKHTTPCookieStoreObserver`) all verified. `NSHTTPCookie.sameSitePolicy()` returns `"strict"`/`"lax"`/`"none"` (or `None` for fresh objects). | [C][R] |
| Remote origin + IPC | **Listing the window + remote URL is not enough for app commands.** Remote origins also require an app ACL manifest (`AppManifest::commands` + `allow-*` permission referenced in the capability). `core:default` plugin commands work once the remote capability matches. | [C][R] |
| Unlisted window | `__TAURI_INTERNALS__` **is still injected** into every webview (including login/remote/unlisted). IPC calls are rejected by ACL. Do not rely on its absence. | [R] |
| Fallback port | Use runtime `app.add_capability(CapabilityBuilder::new(...).remote(format!("http://127.0.0.1:{port}"))...)` before creating the window. Compile-time `http://127.0.0.1:*` also works, but exact origin + dynamic capability is tighter. | [C][R] |
| Tray | `TrayIconBuilder::icon_templated(Image::new_owned(rgba, w, h))`, `show_menu_on_left_click(false)`, `show_menu_on_right_click(true)`. Event `rect` is physical pixels top-left; `tray.rect()` is bogus right after creation, valid after layout. | [C][R][S] |
| Panel | Borderless/transparent/always-on-top window + `panel.ns_window()` → `NSWindow::setLevel(NSPopUpMenuWindowLevel)` (101) + `setCollectionBehavior(CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle)`. `Monitor::work_area()` is physical top-left from `NSScreen.visibleFrame`. | [C][R] |
| Vibrancy | Tauri 2.13.1 bundles `window-vibrancy 0.8.1` and exposes `.effects(EffectsBuilder::new().effect(Effect::Popover)...)`. Direct `window-vibrancy 0.9.0` `apply_vibrancy(...)` also compiles/runs. | [C][R][S] |
| Identifier | `local.niomate.app` builds and runs; `app_data_dir`/`app_config_dir` = `~/Library/Application Support/local.niomate.app`, cache = `~/Library/Caches/local.niomate.app`. | [C][R] |
| Biggest risks | (1) Calling `fetch_profile_identifiers`/`remove_profile` before any WKWebView exists **crashes** (SIGSEGV in WebKit) on macOS 27; (2) WKWebView login/Black-Box acceptance untested; (3) no CLI means no `.app` bundle/signing; (4) hidden-webview timer throttling for renewal must be tested. | [R][S][ ] |

---

## 1. Versions, features, minimum macOS

### 1.1 Exact crate versions (crates.io max stable on 2026-12-24; resolved in probe `Cargo.lock`)

| Crate | Version | Notes |
|---|---|---|
| `tauri` | **2.13.1** | MSRV 1.92; published 2026-12-13. Default features: `wry`, `compression`, `common-controls-v6`, `dynamic-acl`, `x11`, `dbus`. Extra features used: `tray-icon`, `image-png`, `macos-private-api`. |
| `tauri-build` | **2.8.1** | Build script. |
| `tauri-runtime-wry` | **2.14.0** | Resolved by tauri 2.13.1. |
| `tauri-runtime` | **2.13.1** | |
| `tauri-utils` | **2.11.1** | |
| `tauri-codegen` / `tauri-macros` | **2.8.1** | |
| `wry` | **0.58.2** | MSRV 1.92. |
| `tao` | **0.38.0** | MSRV 1.92. |
| `tray-icon` | **0.27.0** | tauri depends on `^0.27`; 0.29 is not semver-compatible with 0.27. |
| `muda` | **0.22.3** | Menus. |
| `window-vibrancy` | **0.8.1** (via tauri) / **0.9.0** (standalone latest) | Both end up in the lockfile if you add 0.9.0 directly. |
| `objc2` | **0.6.5** | |
| `block2` | **0.6.2** | |
| `objc2-foundation` | **0.3.2** | `NSHTTPCookie`, `NSUUID`, `NSSet`, etc. |
| `objc2-web-kit` | **0.3.2** | `WKWebView`, `WKWebsiteDataStore`, `WKHTTPCookieStore`, … |
| `objc2-app-kit` | **0.3.2** | `NSWindow`, `NSWindowCollectionBehavior`, `NSPopUpMenuWindowLevel`, … |
| `objc2-core-foundation` | **0.3.2** | Transitive. |
| `dpi` | **0.1.2** | `Rect`, `Position`, `Size`. |
| `urlpattern` | **0.6.0** | Used by `tauri-utils::url::UrlPattern` for capability `remote.urls`. |
| `image` | **0.25.10** | Only pulled in by `tauri/image-png` (for `Image::from_bytes`). |
| `raw-window-handle` | **0.6.2** | `WebviewWindow` implements `HasWindowHandle` (used by `window-vibrancy`). |
| `tokio` | **1.55.0** | Transitive / `tauri::async_runtime`. |

Official plugins (versions queried from crates.io, **not compiled in the probe**): `tauri-plugin-notification 2.8.1`, `tauri-plugin-single-instance 2.5.5`, `tauri-plugin-autostart 2.7.0`, `tauri-plugin-opener 2.7.3`, `tauri-plugin-window-state 2.5.1`, `tauri-plugin-shell 2.6.0`. Each plugin ships its own permission set; `core:default` does **not** include them.

### 1.2 Minimum macOS versions

| Capability | Minimum macOS | Evidence |
|---|---|---|
| Tauri default `bundle.macOS.minimumSystemVersion` | **10.13** (default string in config) | [S] `tauri-utils/src/config.rs` |
| `WKWebsiteDataStore.dataStoreForIdentifier(_:)` / `profile_identifier` / `data_store_identifier` | **14.0** | [S] wry checks `os_major_version >= 14`, Apple docs; [R] macOS 27 isolated |
| `fetchAllDataStoreIdentifiers` / `removeDataStoreForIdentifier` / `fetch_profile_identifiers` / `remove_profile` | **14.0** | [S][R] |
| `background_throttling` (`inactiveSchedulingPolicy`) | **14.0** | [S] wry checks `os_major_version >= 14` |
| `WKHTTPCookieStore`, `NSHTTPCookie.sameSitePolicy()` | **10.15** | [S] Apple availability in bindings |
| `Effect::LiquidGlassRegular/Clear` | **26.0** | [S] `WindowEffect` docs |
| `EffectsBuilder::interactive` | **27.0** | [S] builder docs |
| `NSPopUpMenuWindowLevel`, `NSWindowCollectionBehavior` | long-standing AppKit | [C] |

**Recommendation:** set `"bundle": { "macOS": { "minimumSystemVersion": "14.0" } }` in `tauri.conf.json`. If <14 support is ever required, the app must detect <14 and refuse to use custom data stores (wry silently falls back to the shared default store, which would leak login cookies between accounts and into the main window).

### 1.3 Feature notes that cost time

- `tauri = { version = "2.13.1", features = ["tray-icon", "image-png", "macos-private-api"] }` — `tray-icon` is required for `tauri::tray`; `image-png` only if you call `Image::from_bytes`/`from_path` on PNG (raw RGBA `Image::new_owned` needs no feature); `macos-private-api` required by `tauri-build` when `macOSPrivateApi: true`.
- `objc2-*` default features are enormous (all bindings). Always use `default-features = false` and list only the classes/features used (exact list in §5.1).

---

## 2. Plain cargo build (no Tauri CLI)

### 2.1 Verdict

**Yes — a minimal Tauri v2 app builds and runs with plain `cargo`.** What plain cargo gives you:

- `cargo build` → debug binary. `tauri::is_dev() == true`. If `build.devUrl` is unset, `frontendDist` is embedded anyway and `WebviewUrl::App("index.html")` resolves to `tauri://localhost/` on macOS. [C][R]
- `cargo build --release --features custom-protocol` → production-like binary (`tauri::is_dev() == false`, assets embedded, `tauri://localhost/`). [C][R]
- What it does **not** do: run `beforeBuildCommand`, produce a `.app` bundle, write `Info.plist`, embed `.icns`, codesign, or notarize. For the POC, run the binary directly or wrap it manually; for release, either add the CLI in CI or hand-build the bundle (open item).

Define a feature alias in `Cargo.toml` so you don't type `tauri/custom-protocol`:

```toml
[features]
custom-protocol = ["tauri/custom-protocol"]
```

### 2.2 Exact minimal project (all files compile and run)

Layout (flat, config next to `Cargo.toml`; a `src-tauri/` layout also works because `tauri.conf.json` defaults to the build script's cwd):

```
tauri-probe/
├── Cargo.toml
├── build.rs
├── tauri.conf.json
├── capabilities/
│   └── default.json
├── icons/
│   └── icon.png          # RGBA PNG; 32x32 is enough for plain cargo
├── dist/
│   └── index.html        # frontendDist; must exist at compile time
└── src/
    └── main.rs
```

`Cargo.toml`:

```toml
[package]
name = "tauri-probe"
version = "0.1.0"
edition = "2021"

[features]
custom-protocol = ["tauri/custom-protocol"]

[build-dependencies]
tauri-build = { version = "2.8.1", features = [] }

[dependencies]
tauri = { version = "2.13.1", features = [] }
```

`build.rs`:

```rust
fn main() {
    tauri_build::build()
}
```

`tauri.conf.json` (minimal working form):

```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "Tauri Probe",
  "version": "0.1.0",
  "identifier": "local.niomate.probe",
  "build": {
    "frontendDist": "./dist"
  },
  "app": {
    "windows": [],
    "security": {
      "csp": null
    }
  },
  "bundle": {
    "active": false,
    "targets": "all",
    "icon": ["icons/icon.png"]
  }
}
```

`capabilities/default.json` (minimum for a local window to use core APIs):

```json
{
  "identifier": "default",
  "description": "Default capability for the main window",
  "windows": ["main"],
  "permissions": ["core:default"]
}
```

`src/main.rs`:

```rust
fn main() {
    tauri::Builder::default()
        .setup(|app| {
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .inner_size(800.0, 600.0)
            .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

`icons/icon.png` must be an **8-bit RGBA PNG** (color type 6). `generate_context!` embeds it as the default window icon; `tauri-codegen` panics with `icon ... is not RGBA` otherwise [S].

### 2.3 Errors hit while proving feasibility, and fixes

| Error (exact text) | Cause | Fix |
|---|---|---|
| `failed to open icon /private/tmp/tauri-probe/icons/icon.png: No such file or directory (os error 2)` | `generate_context!` always loads a PNG default window icon on Unix/macOS, even with `bundle.icon: []` and no windows. | Add `icons/icon.png` (RGBA PNG), or list a PNG in `bundle.icon`. |
| `icon ... is not RGBA` (codegen panic) [S] | PNG is RGB/palette, not RGBA. | Export RGBA (8-bit/color RGBA). |
| `The tauri dependency features on the Cargo.toml file does not match the allowlist defined under tauri.conf.json. Please run tauri dev or tauri build or add the macos-private-api feature.` | `app.macOSPrivateApi: true` without `macos-private-api` Cargo feature. | Add `"macos-private-api"` to `tauri` features (or set config `false`). Runtime is a no-op since 2.12.1, but the build check remains. |
| `The frontendDist configuration is set to "./dist" but this path doesn't exist` [S] | Missing dist dir at compile time. | Create `dist/` (or set `devUrl`). |
| `? couldn't convert the error to tauri::Error` for `url.parse()?` | `tauri::Error::InvalidUrl(url::ParseError)` has no `#[from]`. | `let url: tauri::Url = s.parse().map_err(tauri::Error::InvalidUrl)?;` |
| `unresolved import tauri::Image` | Image is at `tauri::image::Image`. | `use tauri::image::Image;` |
| `objc2-foundation does not have feature NSNumber` | `NSNumber` lives behind the `NSValue` feature. | Enable `NSValue` (not `NSNumber`); add `NSEnumerator` for `NSArray::iter`. |
| `borrow of moved value` / `closure may outlive` with `RcBlock` and `Retained` | Blocks are `'static`; clone `Retained<...>` into the block. | Clone store/handle before `move` closure; keep `Retained<WKWebsiteDataStore>` alive until callback. |
| `cannot find value NSHTTPCookieName` | Cookie property keys must be imported from `objc2_foundation`. | Import `NSHTTPCookieName`, `NSHTTPCookieValue`, etc. |

### 2.4 Build times and sizes (recorded on this machine)

Environment: arm64, Rust 1.95.0, crates.io cache warm (deps downloaded), `/usr/bin/time -p cargo build`:

| Build | Wall time | Notes |
|---|---|---|
| Minimal app, cold debug (`tauri-minimal`, default tauri features) | **29.3 s** (user 133 s) | `cargo build` |
| Full probe, cold debug (tauri + tray-icon + image-png + objc2 crates + window-vibrancy 0.9) | **28.7 s** (user 145 s) | `cargo build` after `cargo clean` |
| Full probe, cold release + `custom-protocol` | **52.5 s** (user 320 s) | `cargo build --release --features custom-protocol` |

Binary sizes: minimal debug 18 MB, full probe debug 25 MB, full probe release **11 MB**.

Note: the very first build in a fresh environment also downloads crates (network-dependent).

### 2.5 Generated files and rebuild caveats

- `tauri-build` writes `gen/schemas/{desktop-schema.json, macOS-schema.json, capabilities.json, acl-manifests.json}` next to `Cargo.toml` (even without the CLI). Capability files can point `$schema` at `../gen/schemas/desktop-schema.json`.
- With `AppManifest::commands(&[...])`, it writes `permissions/autogenerated/<command>.toml` (`allow-<cmd>` / `deny-<cmd>`). Treat both `gen/` and `permissions/autogenerated/` as build artifacts.
- `tauri-build` emits `cargo:rerun-if-changed` for `tauri.conf.json` and the capabilities directory [S]. With `tauri::generate_context!()`, frontend asset embedding happens in the proc macro; changing files in `frontendDist` may not trigger a rebuild until the crate recompiles. Either touch `src/main.rs` in dev or enable `tauri-build`'s `codegen` feature + `tauri::tauri_build_context!()` [S].
- `tauri::generate_context!()` reads `tauri.conf.json` from the crate root (`CARGO_MANIFEST_DIR`); capabilities are resolved relative to the config file's directory.

---

## 3. macOS WKWebView data store isolation

### 3.1 API surface (Tauri 2.13.1 / wry 0.58.2)

- **Preferred:** `WebviewWindowBuilder::profile_identifier([u8; 16])` (added in 2.13; also `WebviewBuilder::profile_identifier`). [C]
- **Deprecated since 2.13.0:** `WebviewWindowBuilder::data_store_identifier([u8; 16])`. Still works and is forwarded to wry; `profile_identifier` takes precedence. [S]
- **wry level:** `WebviewBuilder::with_data_store_identifier([u8; 16])`. [S]
- **macOS mapping** [S] `wry-0.58.2/src/wkwebview/mod.rs`:
  ```rust
  let custom_data_store_available = os_major_version >= 14;
  let data_store = match (attributes.incognito, custom_data_store_available, pl_attrs.data_store_identifier) {
      (true, _, _) => WKWebsiteDataStore::nonPersistentDataStore(mtm),
      (false, true, Some(data_store)) => {
          let identifier = NSUUID::from_bytes(data_store);
          WKWebsiteDataStore::dataStoreForIdentifier(&identifier, mtm)
      }
      _ => WKWebsiteDataStore::defaultDataStore(mtm), // silent fallback on macOS < 14
  };
  config.setWebsiteDataStore(&data_store);
  ```
- **UUID byte format:** 16 raw bytes, passed straight to `NSUUID::from_bytes`; the store directory is named with the lowercase UUID string (observed `.../WebsiteDataStore/6f1c5a2e-9b4d-4e7a-8f01-2a3b4c5d6e7f`). `NSUUID` throws if all 16 bytes are zero [S]. Derive stable bytes per account (e.g. UUIDv5 of `"nio-plus-account:" + userId`).
- **Persistence:** verified across separate process launches. 5 persistent cookies survived; the session-only cookie was dropped at process exit. [R]
- **Isolation:** the account store had 6 cookies while the default store read returned nothing; the main window (default store) and the login window (account store) are separate cookie jars. [R]
- **Where it lives:** unbundled binary → `~/Library/WebKit/<process-name>/WebsiteDataStore/<uuid>/` (probe used `~/Library/WebKit/tauri-probe/...`). Default store is `.../WebsiteData/Default`. A bundled `.app` is expected to use the bundle identifier directory — [ ] confirm after bundling.

### 3.2 Snippet: hidden login window pinned to a profile

```rust
use tauri::{WebviewUrl, WebviewWindowBuilder};

pub const ACCOUNT_A_UUID: [u8; 16] = [
    0x6f, 0x1c, 0x5a, 0x2e, 0x9b, 0x4d, 0x4e, 0x7a,
    0x8f, 0x01, 0x2a, 0x3b, 0x4c, 0x5d, 0x6e, 0x7f,
];

let url: tauri::Url = "https://www.nio.cn/"
    .parse()
    .map_err(tauri::Error::InvalidUrl)?;

let login = WebviewWindowBuilder::new(app, "login-probe", WebviewUrl::External(url))
    .visible(false)
    .focused(false)
    .profile_identifier(ACCOUNT_A_UUID)
    .build()?;
```

Compiled and run; `login.url()` was the expected external URL; the window's cookies landed in the isolated store only. [C][R]

For extra control (e.g. sharing a configuration or setting the store before load), macOS has `WebviewWindowBuilder::with_webview_configuration(Retained<WKWebViewConfiguration>)` [S]:

```rust
use objc2::MainThreadMarker;
use objc2_foundation::NSUUID;
use objc2_web_kit::{WKWebViewConfiguration, WKWebsiteDataStore};

let mtm = MainThreadMarker::new().expect("main thread");
let store = unsafe {
    WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(ACCOUNT_A_UUID), mtm)
};
let config = unsafe { WKWebViewConfiguration::new(mtm) };
unsafe { config.setWebsiteDataStore(&store) };
let login = WebviewWindowBuilder::new(app, "login", WebviewUrl::External(url))
    .with_webview_configuration(config)
    .build()?;
```

(`with_webview_configuration` signature verified in source [S]; this exact snippet was not compiled — use `profile_identifier` first.)

### 3.3 Clearing a single data store

Three levels, from narrowest to broadest:

1. **Only cookies, via records** (verified at runtime: `removeData completed`, subsequent read empty):
   ```rust
   use std::ptr::NonNull;
   use block2::RcBlock;
   use objc2::rc::Retained;
   use objc2::MainThreadMarker;
   use objc2_foundation::{NSArray, NSSet, NSUUID};
   use objc2_web_kit::{
       WKWebsiteDataRecord, WKWebsiteDataStore, WKWebsiteDataTypeCookies,
   };

   pub fn clear_cookies(store: &Retained<WKWebsiteDataStore>) {
       let store_for_block = store.clone();
       let types = NSSet::from_slice(&[unsafe { WKWebsiteDataTypeCookies }]);
       let block = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
           let records = unsafe { records.as_ref() };
           let records_vec = records.to_vec();
           let records = NSArray::from_retained_slice(&records_vec);
           let types = NSSet::from_slice(&[unsafe { WKWebsiteDataTypeCookies }]);
           let done = RcBlock::new(|| println!("removeData completed"));
           unsafe {
               store_for_block.removeDataOfTypes_forDataRecords_completionHandler(
                   &types, &records, &done,
               );
           }
       });
       unsafe { store.fetchDataRecordsOfTypes_completionHandler(&types, &block) };
   }
   ```
2. **Only cookies, simpler** (compiled; not separately runtime-verified): `removeDataOfTypes_modifiedSince_completionHandler(&types, &NSDate::distantPast(), &done)` deletes cookies modified since the distant past (all cookies).
3. **Whole store** (verified after destroying the webview):
   - `app.remove_profile(ACCOUNT_A_UUID).await` → `Ok(())`; `app.fetch_profile_identifiers().await` went from `Ok([[111, 28, ...]])` to `Ok([])`. [R]
   - Direct: `WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&NSUUID::from_bytes(uuid), &block, mtm)` [S].
   - **Requirement:** all WKWebViews using the store must be closed/released first (Apple docs and Tauri doc comment). Destroy the login window and wait a moment before removal.
4. **All data types:** `WKWebsiteDataStore::allWebsiteDataTypes(mtm)` returns the full `NSSet<NSString>` to pass to the same APIs [S]. Use `WKWebsiteDataTypeCookies` alone if only auth cookies should be cleared; include `WKWebsiteDataTypeLocalStorage`, `WKWebsiteDataTypeIndexedDBDatabases`, `WKWebsiteDataTypeDiskCache`, etc. for full logout.

### 3.4 Pitfalls (all hit or read during the probe)

1. **`fetch_profile_identifiers` / `remove_profile` crash before any WKWebView exists.** Calling either from `setup` before creating any webview produced `SIGSEGV` in `WebKit::WebsiteDataStore::fetchAllDataStoreIdentifiers` → `WTF::RunLoop::dispatch` → `os_unfair_lock_lock` on null (crash report `tauri-probe-*.ips`). After creating a (hidden) webview first, both worked. **Rule:** create/initialize at least one webview (or defer until after the first window exists) before listing/removing profiles; do it on/after `setup` with a short delay. [R] Observed on macOS 27.0 / Tauri 2.13.1 / wry 0.58.2.
2. **Retain the `WKWebsiteDataStore` / `WKHTTPCookieStore` until the async callback fires.** A `getAllCookies` read where the local `Retained<WKWebsiteDataStore>` was dropped at closure exit never invoked the callback; keeping the store alive (leaked for the short probe process, or stored in main-thread state) made it work. [R]
3. **Silent fallback on macOS < 14.** No error is returned; you get `defaultDataStore`. Enforce `minimumSystemVersion: "14.0"` or check `NSProcessInfo.operatingSystemVersion().majorVersion >= 14` and fail closed.
4. **No `flushStore`.** WKWebView has no flush API. Persistence worked when the app kept running a few seconds after `Set-Cookie`; immediate-exit durability (kill right after login) is still an open Phase 2 test item. [ ] Electron's `cookies.flushStore()` has no equivalent.
5. **Removing a profile requires closing its webviews first**; otherwise you get an error (`removeDataStoreForIdentifier` completion receives `NSError`; Tauri maps it to an error).
6. **Store identity for migration:** Electron `session.fromPartition("persist:nio-plus-account")` data is Chromium storage under Electron's userData and is **not** readable by WKWebView. Plan to re-login once or seed `SavedLogin.token` via `WKHTTPCookieStore` (§5.5).

---

## 4. Accessing the WKWebView from Tauri

### 4.1 `with_webview` semantics

```rust
pub fn with_webview<F: FnOnce(crate::webview::PlatformWebview) + Send + 'static>(
    &self,
    f: F,
) -> crate::Result<()>
```

- **Non-blocking / asynchronous.** `with_webview` queues a task onto the main-thread event loop via `EventLoopProxy::send_event(Message::TaskWithEventLoop(...))` (which signals the CFRunLoop) and returns immediately. The closure runs later on the main thread. [S] `tauri-runtime-wry-2.14.0/src/lib.rs:1500-1518`, `tao-0.38.0/src/platform_impl/macos/event_loop.rs:342-354`.
- **Main thread guaranteed.** Inside the closure `MainThreadMarker::new()` succeeded in both a plain window and the panel. [R]
- **Runs immediately after queueing, not after page load.** Calling it right after `build()` and evaluating JS returned `{"href":"about:blank","title":""}`. To read the loaded page, hook `WebviewWindowBuilder::on_page_load(...)` or evaluate in a loop until `location.href !== "about:blank"` / `document.readyState === "complete"`. [R]
- If the window is destroyed before the queued task runs, the closure is skipped (runtime-wry looks up the window/webview and does nothing if absent). [S]
- The closure must be `Send + 'static`; `PlatformWebview` itself is passed by value on the main thread.

### 4.2 `PlatformWebview` accessors (macOS)

| Method | Return type | What it is | Evidence |
|---|---|---|---|
| `webview.inner()` | `*mut std::ffi::c_void` | `WKWebView*` (actual object is wry's `WryWebView` subclass) | [C][R] log: `wk=<wry::wkwebview::class::wry_web_view::WryWebView0.58.2: 0x...>` |
| `webview.ns_window()` | `*mut std::ffi::c_void` | `NSWindow*` (actual object is `TaoWindow` subclass) | [C][R] log: `ns_window=<TaoWindow: 0x...>` |
| `webview.controller()` | `*mut std::ffi::c_void` | `WKUserContentController*` | [S] |

### 4.3 Safe borrow and JS evaluation

```rust
use objc2::MainThreadMarker;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSError, NSString};
use objc2_web_kit::WKWebView;

let panel_for_js = panel.clone();
panel.with_webview(move |webview| {
    // Runs on the main thread, queued asynchronously.
    let mtm = MainThreadMarker::new().expect("with_webview runs on main thread");
    let _ = mtm;

    let wk: &WKWebView = unsafe { &*webview.inner().cast::<WKWebView>() };

    // Option A: objc2 evaluateJavaScript with a completion block.
    let js = NSString::from_str("JSON.stringify({href: location.href, title: document.title})");
    let block = block2::RcBlock::new(
        |result: *mut AnyObject, err: *mut NSError| {
            let text = if result.is_null() {
                "null".to_string()
            } else {
                unsafe {
                    (&*result)
                        .downcast_ref::<NSString>()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("{:?}", &*result))
                }
            };
            println!("evaluateJavaScript -> {text} (err_null={})", err.is_null());
        },
    );
    unsafe { wk.evaluateJavaScript_completionHandler(&js, Some(&block)) };

    // Option B: Tauri's own eval (queues on the main thread).
    let _ = panel_for_js.eval("console.log('eval via tauri')");
})?;
```

- `evaluateJavaScript_completionHandler` expects `&NSString` and `Option<&DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>>`; `RcBlock::new` coerces. [C][R]
- Result is an ObjC object (`__NSCFString` for string results); downcast to `NSString` before printing. Printing the raw pointer prints an address. [R]
- The raw pointers are borrowed for the closure's duration. Do not store them without retaining (`unsafe { Retained::retain(ptr.cast::<WKWebView>()) }`) and only use AppKit/WebKit objects on the main thread. [S]

### 4.4 Tauri JS evaluation API (no objc2 needed)

```rust
panel.eval("document.title = 'panel-ready'")?;
panel.eval_with_callback("1 + 1", |result| {
    println!("eval_with_callback result={result}"); // serialized JSON string, e.g. "2"
})?;
```

- `WebviewWindow::eval` / `eval_with_callback` delegate to `Webview::eval*` → wry `evaluate_script`. [C][R]
- `eval_with_callback`'s result is a JSON-serialized string (`"2"` for the number 2; `"\"...\""` for a string). Exceptions are ignored on Windows; on macOS errors surface as JS exceptions in the webview console [S].
- `WebviewWindow::eval` is the simplest way to run JS; use `with_webview` + `evaluateJavaScript` only when you need the ObjC objects (cookies, data store, `configuration()`, etc.).

### 4.5 `ns_window()` outside `with_webview`

- `WebviewWindow::ns_window() -> crate::Result<*mut c_void>` exists on macOS. [C]
- It is implemented as a blocking getter: sends `WindowMessage::RawWindowHandle` to the main thread and waits (`rx.recv()`); if called on the main thread it executes inline. [S] `tauri-runtime-wry-2.14.0/src/lib.rs:201-212, 240-254`.
- Returned pointer is an autoreleased `NSWindow*` valid while the window lives; the probe cast it to `*mut NSWindow` and called `setLevel`/`setCollectionBehavior` in `setup` without issue. [C][R]
- For background threads: call `app.run_on_main_thread(...)` and re-fetch the window via `app.get_webview_window(label)` inside; or do the native work inside `with_webview` (already on main thread). Never mutate AppKit state off the main thread.

---

## 5. Reading and writing cookies with objc2

### 5.1 Cargo dependencies (exact features that compiled and ran)

```toml
[dependencies]
objc2 = "0.6.5"
block2 = "0.6.2"
objc2-foundation = { version = "0.3.2", default-features = false, features = [
  "std", "alloc",
  "NSObject", "NSString", "NSArray", "NSDictionary", "NSSet", "NSDate", "NSUUID",
  "NSValue",          # provides NSNumber::numberWithBool / numberWithDouble
  "NSEnumerator",     # required for NSArray::iter / NSSet::iter
  "NSHTTPCookie", "NSURL", "NSData", "NSGeometry", "block2",
] }
objc2-web-kit = { version = "0.3.2", default-features = false, features = [
  "std", "block2",
  "WKWebView", "WKWebViewConfiguration",
  "WKHTTPCookieStore", "WKWebsiteDataStore", "WKWebsiteDataRecord",
] }
objc2-app-kit = { version = "0.3.2", default-features = false, features = [
  "std", "NSWindow", "NSApplication", "NSScreen", "NSView", "NSResponder",
] }
```

Notes:
- There is **no** `NSNumber` feature on `objc2-foundation`; it is under `NSValue`.
- `NSMutableDictionary` is under the `NSDictionary` feature.
- `WKHTTPCookieStore`'s feature pulls in `NSHTTPCookie` and `NSArray` automatically, but our code also calls `NSHTTPCookie` methods directly, so keep it explicit.
- `WKWebsiteDataRecord` is needed for the data-record clearing APIs.
- The probe's full dependency set compiled with these features; trimming further is possible but not necessary (compile time is dominated by tauri).

### 5.2 Getting the cookie store

```rust
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::NSUUID;
use objc2_web_kit::{WKHTTPCookieStore, WKWebsiteDataStore};

pub fn cookie_store_for(identifier: [u8; 16], mtm: MainThreadMarker) -> Retained<WKHTTPCookieStore> {
    let uuid = NSUUID::from_bytes(identifier);
    // macOS 14+; throws if identifier is all zeroes.
    let store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) };
    unsafe { store.httpCookieStore() }
}
```

The `WKHTTPCookieStore` is `MainThreadOnly`; all calls below happen on the main thread (setup, `run_on_main_thread`, or inside `with_webview`). [C][R]

### 5.3 Reading cookies (`getAllCookies`)

```rust
use std::ptr::NonNull;
use block2::RcBlock;
use objc2_foundation::{NSArray, NSHTTPCookie};
use objc2_web_kit::WKHTTPCookieStore;

#[derive(Debug, Clone)]
pub struct CookieSnapshot {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires_at: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
    pub session_only: bool,
}

pub fn snapshot_cookie(cookie: &NSHTTPCookie) -> CookieSnapshot {
    CookieSnapshot {
        name: cookie.name().to_string(),
        value: cookie.value().to_string(),
        domain: cookie.domain().to_string(),
        path: cookie.path().to_string(),
        expires_at: cookie.expiresDate().map(|d| d.timeIntervalSince1970()),
        secure: cookie.isSecure(),
        http_only: cookie.isHTTPOnly(),
        same_site: cookie.sameSitePolicy().map(|p| p.to_string()),
        session_only: cookie.isSessionOnly(),
    }
}

pub fn read_cookies(store: &WKHTTPCookieStore) {
    let block = RcBlock::new(|cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let cookies = unsafe { cookies.as_ref() };
        for cookie in cookies.iter() {
            println!("[cookies] {:?}", snapshot_cookie(&cookie));
        }
    });
    unsafe { store.getAllCookies(&block) };
}
```

Runtime observation [R] (page at `http://127.0.0.1:17999/login.html` set five cookies via `Set-Cookie`, plus one via JS):

| Cookie | secure | http_only | same_site | session_only | expires_at |
|---|---|---|---|---|---|
| `nio-account-info=token-abc` (`HttpOnly; Max-Age=86400`) | false | **true** | `Some("none")` | false | now + 24 h |
| `nio-secure=sec` (`Secure`) | **true** | false | `Some("none")` | false | now + 24 h |
| `nio-samesite-strict=ss` (`SameSite=Strict`) | false | false | `Some("strict")` | false | now + 24 h |
| `nio-samesite-lax=lx` (`SameSite=Lax`) | false | false | `Some("lax")` | false | now + 24 h |
| `nio-session=sess` (no Max-Age) | false | false | `Some("none")` | **true** | `None` |
| `js_cookie=from_js` (`document.cookie`, `max-age=86400`) | false | false | `Some("none")` | false | now + 24 h |

Key observations:
- **SameSite is exposed** via `NSHTTPCookie.sameSitePolicy()` (macOS 10.15+). Values are the canonical strings `"strict"` / `"lax"`; cookies stored by WebKit **without** a SameSite attribute report `Some("none")` on macOS 27 (there is no public `NSHTTPCookieSameSiteNone` constant; compare the string). A freshly constructed `NSHTTPCookie` without the SameSite key returns `None`. [R]
- `expiresDate` is `None` + `isSessionOnly == true` for session cookies; these are dropped when the process exits (verified: 5 persistent cookies survived to the next launch, the session cookie did not). [R]
- Values are returned as stored (URI-encoded strings remain encoded; decode with `decodeURIComponent` / `urlencoding` in Rust when parsing `nio-account-info`).

### 5.4 Setting and deleting cookies

```rust
pub fn set_cookie(store: &WKHTTPCookieStore, cookie: &NSHTTPCookie) {
    let done = RcBlock::new(|| println!("setCookie completed"));
    unsafe { store.setCookie_completionHandler(cookie, Some(&done)) };
}

pub fn delete_cookie(store: &WKHTTPCookieStore, cookie: &NSHTTPCookie) {
    let done = RcBlock::new(|| println!("deleteCookie completed"));
    unsafe { store.deleteCookie_completionHandler(cookie, Some(&done)) };
}
```

`setCookies_completionHandler(&NSArray<NSHTTPCookie>, Some(&block))` is available for batch injection [S].

### 5.5 Creating a cookie (Electron `seedSiteCookie` parity)

Electron's `seedSiteCookie` (`electron/nio-account.ts:155-167`) sets:

```ts
url: "https://www.nio.cn/", domain: ".nio.cn", path: "/", name: "nio-account-info",
value: encodeURIComponent(JSON.stringify({ token, token_type: tokenType ?? "Bearer", type: "login",
  brand: "nio", avatar: "", nike_name: "", account_id: userId })),
expirationDate: login.expiresAt ? floor(expiresAt/1000) : now + 604800,
secure: true, sameSite: "lax"
```

It does **not** set `httpOnly`. The `objc2` equivalent (compiled and verified with `.nio.cn`, Secure, SameSite=Lax) [C][R]:

```rust
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSDate, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName,
    NSHTTPCookiePath, NSHTTPCookiePropertyKey, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy,
    NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary, NSNumber, NSString,
};

// Usage:
// let c = make_site_cookie(
//     "nio-account-info", &encoded_value, ".nio.cn", "/",
//     login_expires_at_secs, true, Some(unsafe { NSHTTPCookieSameSiteLax }),
// ).expect("cookieWithProperties returned nil");

pub fn make_site_cookie(
    name: &str,
    value: &str,          // already encodeURIComponent(JSON.stringify(...))
    domain: &str,         // ".nio.cn"
    path: &str,           // "/"
    expires_at: f64,      // Unix seconds
    secure: bool,
    same_site: Option<&NSString>, // Some(unsafe { NSHTTPCookieSameSiteLax })
) -> Option<Retained<NSHTTPCookie>> {
    let props = NSMutableDictionary::<NSHTTPCookiePropertyKey, AnyObject>::new();
    let ns_name = NSString::from_str(name);
    let ns_value = NSString::from_str(value);
    let ns_domain = NSString::from_str(domain);
    let ns_path = NSString::from_str(path);
    let expires = NSDate::dateWithTimeIntervalSince1970(expires_at);
    let secure_num = NSNumber::numberWithBool(secure);
    unsafe {
        props.insert(NSHTTPCookieName, &ns_name);
        props.insert(NSHTTPCookieValue, &ns_value);
        props.insert(NSHTTPCookieDomain, &ns_domain);
        props.insert(NSHTTPCookiePath, &ns_path);
        props.insert(NSHTTPCookieExpires, &expires);
        props.insert(NSHTTPCookieSecure, &secure_num);
        if let Some(ss) = same_site {
            props.insert(NSHTTPCookieSameSitePolicy, ss);
        }
    }
    unsafe { NSHTTPCookie::cookieWithProperties(&props) }
}
```

Verified output of `snapshot_cookie` on the created object [R]:

```
CookieSnapshot { name: "nio-account-info", value: "encoded-json-value", domain: ".nio.cn",
  path: "/", expires_at: Some(1798686036.0), secure: true, http_only: false,
  same_site: Some("lax"), session_only: false }
```

Cookie creation gotchas:

- **No public HTTPOnly property key.** `NSHTTPCookiePropertyKey` exposes Name, Value, OriginURL, Version, Domain, Path, Secure, Expires, Comment, CommentURL, Discard, MaximumAge, Port, SetByJavaScript, SameSitePolicy — but not HttpOnly. You can read `isHTTPOnly()` but cannot set it through `cookieWithProperties:`. Parity with Electron is fine because `seedSiteCookie` does not set HttpOnly. If a future cookie must be HttpOnly, seed it via a `Set-Cookie` response header (e.g. from the local server) or accept it being JS-visible. [S]
- **Use `NSHTTPCookieDomain` (leading dot preserved) or `NSHTTPCookieOriginURL`.** The property dictionary requires enough keys for a valid cookie (name, value, domain or origin URL, path). Missing/invalid keys make `cookieWithProperties:` return `nil` (hence `Option`).
- **Values must be pre-encoded** exactly as Electron does; `NSHTTPCookie` does not URL-encode for you.
- **`SameSite` key:** `NSHTTPCookieSameSitePolicy` with `NSHTTPCookieSameSiteLax` or `NSHTTPCookieSameSiteStrict` (both `&'static NSString`). `NSHTTPCookieSameSiteLax` must be accessed in `unsafe` because it is an `extern "C"` static.
- **400-day clamp (WebKit behavior):** setting a cookie with expiry `1_900_000_000` (2030-03-17) was stored as `1_832_639_877` = **now + 400.1 days**. WebKit clamps cookie lifetime to 400 days (RFC 6265bis). NIO token expiries are expected to be well within this; if `login.expiresAt` is ever > 400 days, expect clamping. [R]
- **`Secure` cookie on `http://127.0.0.1`:** the probe set a `Secure` cookie from the local HTTP server and it was stored (`secure: true`); WebKit treats loopback as trustworthy. Real login uses `https://www.nio.cn`. [R]

### 5.6 `WKHTTPCookieStoreObserver` (cookiesDidChange)

Feasible with `objc2::define_class!`. The protocol is `MainThreadOnly` and its only method is optional:

```rust
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol};
use objc2_web_kit::{WKHTTPCookieStore, WKHTTPCookieStoreObserver};

struct CookieObserverIvars {
    on_change: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = CookieObserverIvars]
    struct CookieObserver;

    unsafe impl NSObjectProtocol for CookieObserver {}

    unsafe impl WKHTTPCookieStoreObserver for CookieObserver {
        #[unsafe(method(cookiesDidChangeInCookieStore:))]
        fn cookies_did_change(&self, cookie_store: &WKHTTPCookieStore) {
            println!("cookiesDidChangeInCookieStore fired");
            read_cookies(cookie_store); // still need getAllCookies for values
            (self.ivars().on_change)();
        }
    }
);

impl CookieObserver {
    fn new(mtm: MainThreadMarker, on_change: impl Fn() + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(CookieObserverIvars {
            on_change: Box::new(on_change),
        });
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    // The cookie store does NOT retain its observers; keep them alive for the process lifetime.
    static OBSERVERS: std::cell::RefCell<Vec<Retained<CookieObserver>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub fn add_observer(store: &WKHTTPCookieStore, mtm: MainThreadMarker) {
    let observer = CookieObserver::new(mtm, || println!("observer callback"));
    let obj = ProtocolObject::from_ref(&*observer);
    unsafe { store.addObserver(obj) };
    OBSERVERS.with(|v| v.borrow_mut().push(observer));
}
```

Verified [C][R]:
- `cookiesDidChangeInCookieStore:` fired after `setCookie` and after `deleteCookie` (callback ran on the main thread).
- **The store does not retain the observer** (Apple docs in the binding): keep it alive. Because the class is `MainThreadOnly`, `Retained<CookieObserver>` is `!Send` and cannot go into `app.manage`; use a `thread_local!`, a main-thread-only state holder, or leak it for the app lifetime.
- The callback receives the cookie store, but still needs `getAllCookies` to read values (or diff against a cached snapshot to detect rotated/extended/unchanged).
- **Observer vs polling:** observer is better for detecting changes promptly and avoiding a 30 s poll; keep `getAllCookies` polling as a fallback/reconciliation (observer can coalesce and doesn't say which cookie changed). Debounce/guard against reentrancy: setting cookies inside `cookiesDidChange` triggers the observer again; also the observer is only registered on the account store you pass in, not on the default store.
- `removeObserver(&ProtocolObject::from_ref(&*observer))` before dropping; in the probe observers live until process exit. [S]

---

## 6. Tray icon and pop-up panel

### 6.1 Tray icon

Compiled and run [C][R] (`/tmp/tauri-probe/src/tray.rs`):

```rust
use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

pub fn setup(app: &tauri::App) -> tauri::Result<()> {
    // Raw RGBA (row-major, top-to-bottom). For a template icon, only alpha matters.
    let rgba = vec![0u8; 18 * 18 * 4];
    let icon = Image::new_owned(rgba, 18, 18);

    // Or decode an embedded PNG (needs the `image-png` feature on `tauri`).
    let png_icon = Image::from_bytes(include_bytes!("../icons/icon-tray.png"))?;

    let refresh_item = MenuItem::with_id(app, "refresh", "立即刷新（车辆 + 换电）", true, None::<&str>)?;
    let open_item = MenuItem::with_id(app, "open", "打开看板", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = MenuBuilder::new(app)
        .item(&refresh_item)
        .item(&open_item)
        .separator()
        .item(&quit_item)
        .build()?;

    let tray = TrayIconBuilder::with_id("nio-tray")
        .icon_templated(icon)            // macOS template image (alpha only)
        .tooltip("NIO Mate")
        .title("82%")                    // macOS menu-bar title
        .menu(&menu)
        .show_menu_on_left_click(false)  // left click -> TrayIconEvent::Click
        .show_menu_on_right_click(true)  // right click -> native context menu
        .on_menu_event(|app, event| {
            println!("menu event id={}", event.id().as_ref());
            if event.id().as_ref() == "quit" {
                app.exit(0);
            }
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button, button_state, rect, position, ..
            } => {
                println!("click {button:?} {button_state:?} pos={position:?} rect={rect:?}");
                let scale = tray.app_handle().primary_monitor().ok().flatten()
                    .map(|m| m.scale_factor()).unwrap_or(1.0);
                let p = rect.position.to_physical::<f64>(scale);
                let s = rect.size.to_physical::<f64>(scale);
                println!("rect physical: x={} y={} w={} h={}", p.x, p.y, s.width, s.height);
                if button == MouseButton::Left && button_state == MouseButtonState::Up {
                    // toggle panel here
                }
            }
            other => println!("other tray event: {other:?}"),
        })
        .build(app)?;

    let _ = png_icon;
    Ok(())
}
```

Findings:

- **Template icon:** `TrayIconBuilder::icon_templated(Image)` (new in 2.13; `icon_as_template` is deprecated since 2.13.0). `icon_is_template()` returned `Ok(true)` after creation. [C][R][S] Template images are drawn using **only the alpha channel**, recoloured by macOS for light/dark menu bar. Use an 18×18 pt design (36×36 px @2x) with a transparent background and opaque glyph.
- **Raw RGBA:** `tauri::image::Image::new_owned(rgba: Vec<u8>, width: u32, height: u32)`; RGBA8 row-major top-to-bottom, no feature gate. `Image::from_bytes` / `from_path` require `image-png` (or `image-ico`) and decode to RGBA. [C][S]
- **Left/right click:** set `show_menu_on_left_click(false)` and `show_menu_on_right_click(true)` (default true). With a menu set and `show_menu_on_left_click(false)`, left clicks arrive as `TrayIconEvent::Click` and right clicks pop the menu. [C][S]
- **`TrayIconEvent::Click` fields:** `id`, `position: PhysicalPosition<f64>`, `rect: Rect { position: Position, size: Size }`, `button: MouseButton`, `button_state: MouseButtonState`. `TrayIconEvent` is `#[non_exhaustive]`; match with `..`/`_`. [C][S]
- **`rect` coordinates on macOS:** tray-icon 0.27 computes `get_tray_rect` by converting the NSStatusItem window frame from logical points to **physical pixels** (`to_physical(backingScaleFactor)`) and flipping to **top-left origin**. So `rect.position` is already `Physical`; `rect.position.to_physical::<f64>(scale)` is a harmless no-op for physical and still correct if a future version reports logical. [S] `tray-icon-0.27.0/src/platform_impl/macos/mod.rs:569-586`
- **`tray.rect()` timing:** immediately after `build()` it returned a placeholder `Rect { position: Physical((0, 1440)), size: Physical(68x0) }`; after ~1.2 s it returned the real `Rect { position: Physical((2600, 0)), size: Physical(68x30) }`. **Use the rect carried by `TrayIconEvent::Click`** (accurate at click time) rather than querying right after creation. [R]
- **Updating the tray every 30 s** (parity with Electron `electron/tray.ts`): keep the `TrayIcon` handle (or `app.tray_by_id("nio-tray")`), then `tray.set_title(Some("82%"))`, `tray.set_tooltip(Some(tooltip))`, `tray.set_menu(Some(menu))`, `tray.set_icon_templated(Some(icon))`. `app.tray_by_id("nio-tray")` and `set_title`/`set_tooltip`/`set_menu` compiled; the probe only exercised `rect()`/`icon_is_template()` at runtime. [C][S]
- `TrayIconBuilder::on_menu_event` is a global menu handler (also receives app/window menu events); compare `event.id().as_ref()` with your item IDs. [S]

### 6.2 Pop-up panel window (342×470, borderless, transparent, always on top)

Compiled and run hidden [C][R] (`/tmp/tauri-probe/src/panel.rs`):

```rust
use objc2_app_kit::{NSPopUpMenuWindowLevel, NSWindow, NSWindowCollectionBehavior};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::{WebviewUrl, WebviewWindowBuilder};

pub const PANEL_W: f64 = 342.0;
pub const PANEL_H: f64 = 470.0;
pub const LOCAL_ORIGIN: &str = "http://127.0.0.1:17659";

let url: tauri::Url = format!("{LOCAL_ORIGIN}/tray.html")
    .parse()
    .map_err(tauri::Error::InvalidUrl)?;

let panel = WebviewWindowBuilder::new(app, "panel", WebviewUrl::External(url))
    .title("NIO Mate")
    .inner_size(PANEL_W, PANEL_H)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)                 // no-op on macOS (see below)
    .visible(false)
    .focused(false)
    .visible_on_all_workspaces(true)
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .effects(
        EffectsBuilder::new()
            .effect(Effect::Popover)
            .state(EffectState::FollowsWindowActiveState)
            .radius(12.0)
            .build(),
    )
    .on_navigation(|url| {
        url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == Some(17659)
    })
    .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Deny)
    .build()?;

// Native NSWindow tweaks: pop-up-menu level + all spaces + full-screen auxiliary.
let ns_window_ptr = panel.ns_window()? as *mut NSWindow;
unsafe {
    let ns_window: &NSWindow = &*ns_window_ptr;
    ns_window.setLevel(NSPopUpMenuWindowLevel); // 101
    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setHasShadow(false);
    ns_window.setHidesOnDeactivate(false);
}
```

- **`skip_taskbar(true)` is a no-op on macOS** (`runtime-wry`'s `skip_taskbar` for macOS/iOS/Android returns `self`). It does not hurt; Dock icon behavior is controlled by activation policy / `LSUIElement` (not tested here). [S]
- **`focused(false)` / `visible(false)`**: the window is created hidden and unfocused (the probe's `is_visible` from JS returned `false`); show it from the tray click handler. [C][R]
- **Hide on focus loss** (parity with Electron `blur` → `hide()`):
  ```rust
  tauri::Builder::default()
      .on_window_event(|window, event| {
          if let tauri::WindowEvent::Focused(false) = event {
              if window.label() == "panel" {
                  let _ = window.hide();
              }
          }
      })
  ```
  Compiled; not exercised interactively. Because clicking the tray icon first blurs/hides the panel and then delivers the click, keep the Electron **350 ms `lastHiddenAt` debounce** in the tray toggle handler (`electron/tray-panel.ts`). [S][ ]
- **Focus loss + DevTools:** Electron skips blur-hide when DevTools is open; Tauri has no `isDevToolsOpened` check in the blur handler — gate on `cfg!(debug_assertions)` or a debug flag. [ ]
- **Window levels:** `NSPopUpMenuWindowLevel = 101` (`objc2_app_kit::NSPopUpMenuWindowLevel`). Also available: `NSStatusWindowLevel = 25`, `NSFloatingWindowLevel = 3`, `NSMainMenuWindowLevel = 24`, `NSScreenSaverWindowLevel = 1000`. `setCollectionBehavior` flags: `CanJoinAllSpaces`, `FullScreenAuxiliary`, `IgnoresCycle` (verified compile; visual stacking over full-screen apps not verified interactively). [C][S][ ]
- **`NSPopUpMenuWindowLevel` vs `set_always_on_top`:** `always_on_top(true)` maps to a floating level; the explicit `setLevel(101)` is what Electron's `setAlwaysOnTop(true, "pop-up-menu")` does. Call it after build (or on every show if the system resets level).
- **Panel creation failure/retry:** build the panel lazily in the tray click handler (like Electron `ensureWindow`) and destroy it on failure, or create it hidden at startup and show/hide. The probe created it at startup hidden. [ ]

### 6.3 Monitor work area and placement

- `Monitor::work_area() -> &PhysicalRect<i32, u32>` (fields `position: PhysicalPosition<i32>`, `size: PhysicalSize<u32>`). On macOS it is computed from `NSScreen.visibleFrame()` and converted to top-left physical coordinates; it excludes the menu bar and Dock. [S] `tauri-runtime-wry-2.14.0/src/monitor/macos.rs`
- Runtime observation on this machine (3440×1350 display, scale 1): `work_area = position (0, 30), size 3440x1320` (menu bar 30 px excluded). [R]
- `monitor_from_point(x, y)` takes **physical** top-left coordinates (`CGDisplayBounds`); `current_monitor()`, `primary_monitor()`, `available_monitors()` return `Monitor`; `Monitor::position()/size()/scale_factor()/name()` exist. [C][R][S]
- Placement parity with `docs/contracts/desktop-ipc.md` §5.2 (compiled; ran without error [C][R]):

```rust
pub fn place_panel(
    panel: &tauri::WebviewWindow,
    tray_rect: tauri::Rect,
    scale: f64,
) -> tauri::Result<()> {
    let pos = tray_rect.position.to_physical::<f64>(scale);
    let size = tray_rect.size.to_physical::<f64>(scale);
    let anchor_x = pos.x + size.width / 2.0;
    let anchor_y = pos.y + size.height;

    let monitor = panel.monitor_from_point(anchor_x, anchor_y)?;
    let area = match monitor.or(panel.primary_monitor()?) {
        Some(m) => *m.work_area(),
        None => return Ok(()),
    };

    let win_size = panel.outer_size()?;
    let gap = 6.0 * scale;
    let margin = 8.0 * scale;
    let w = win_size.width as f64;
    let h = win_size.height as f64;
    let area_x = area.position.x as f64;
    let area_y = area.position.y as f64;
    let area_w = area.size.width as f64;
    let area_h = area.size.height as f64;

    let max_x = (area_x + area_w - w - margin).max(area_x + margin);
    let x = (anchor_x - w / 2.0).clamp(area_x + margin, max_x);
    let y = (anchor_y + gap).round();
    let max_h = (area_y + area_h - y - margin).max(240.0 * scale);
    if h > max_h {
        panel.set_size(tauri::PhysicalSize::new(w as u32, max_h as u32))?;
    }
    panel.set_position(tauri::PhysicalPosition::new(x.round() as i32, y as i32))?;
    Ok(())
}
```

- `Rect` (`tauri::Rect`) holds `position: dpi::Position` and `size: dpi::Size` (logical or physical variants). On macOS tray rects are already physical; `to_physical(scale)` is safe for both variants. [C][R][S]
- The probe passed a synthetic physical tray rect `(900, 0, 24, 24)` and scale 1.0; no errors. Interactive verification of positioning/height clamp against real screens remains a Phase 2 item. [ ]

### 6.4 `background_throttling` on macOS

- `WebviewWindowBuilder::background_throttling(tauri::utils::config::BackgroundThrottlingPolicy)`; values `Disabled`, `Suspend`, `Throttle`. [C][S]
- On macOS 14+, wry sets the `WKPreferences` key `inactiveSchedulingPolicy` via KVC (`setValue:forKey:`): `Disabled → None`, `Suspend → Suspend`, `Throttle → Throttle`. On <14 it is silently ignored. [S] `wry-0.58.2/src/wkwebview/mod.rs:544-566`
- Default (unset) leaves WebKit's default scheduling; for the hidden login renewal window and the 30 s tray panel refresh, explicitly choose `Throttle` or `Disabled` and measure. Electron's `backgroundThrottling: true` corresponds roughly to `Throttle`, not `Disabled`. [S][ ]
- This uses an AppKit/WebKit KVC key that is not public API; acceptable for a non-App-Store utility, note for compliance review.

### 6.5 Vibrancy / visual effects

Two equivalent routes; the probe compiled and ran both (use **one**, not both):

1. **Tauri built-in (recommended, no extra crate).** Tauri 2.13.1 depends on `window-vibrancy 0.8.1` and maps `Effect` to `NSVisualEffectMaterial` [S]:
   ```rust
   use tauri::window::{Effect, EffectState, EffectsBuilder};

   WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
       .transparent(true)
       .effects(
           EffectsBuilder::new()
               .effect(Effect::Sidebar) // Electron vibrancy: "sidebar"
               .state(EffectState::FollowsWindowActiveState)
               .radius(0.0)
               .build(),
       )
   ```
   Builder methods: `effect`, `effects`, `state`, `radius`, `color` (Windows), `interactive` (macOS 27+). `set_effects(...)` on the window updates at runtime. `Effect` variants include `Sidebar`, `Popover`, `HudWindow`, `UnderWindowBackground`, `WindowBackground`, `Menu`, `Tooltip`, `ContentBackground`, plus `LiquidGlassRegular` / `LiquidGlassClear` (macOS 26+, with fallback to the visual-effect material on older macOS). [S]
2. **Standalone `window-vibrancy 0.9.0`:**
   ```rust
   use window_vibrancy::{apply_vibrancy, clear_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

   apply_vibrancy(
       &panel, // WebviewWindow implements raw_window_handle::HasWindowHandle
       NSVisualEffectMaterial::Popover,
       Some(NSVisualEffectState::FollowsWindowActiveState),
       Some(12.0),
   )?;
   // clear_vibrancy(&panel)?;
   ```
   Compiled and ran. `NSVisualEffectMaterial` variants include `Sidebar`, `Popover`, `Menu`, `HudWindow`, `HeaderView`, `Sheet`, `WindowBackground`, `UnderWindowBackground`, `UnderPageBackground`, `ContentBackground`, `FullScreenUI`, `Tooltip`, `TitleBar`, `Selection` (older ones deprecated). `NSVisualEffectState`: `FollowsWindowActiveState`, `Active`, `Inactive`. 0.9.0 also adds `apply_liquid_glass` / `LiquidGlassOptions` for macOS 26+. [C][S]
- **Requirements:** window must be `transparent(true)`; `macOSPrivateApi: true` + `macos-private-api` feature (no-op runtime since 2.12.1, but keeps config parity with older versions and satisfies `tauri-build`). [S]
- Visual result (does `Sidebar` look right over the existing React CSS, does `radius` clip correctly, Liquid Glass on macOS 26/27) is **not** verified — Phase 2 visual check. [ ]

---

## 7. Origin and capability strategy

### 7.1 Capability JSON for remote URLs

Schema (verified by build + runtime):

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "main-remote",
  "description": "Main window loaded from the local HTTP server",
  "windows": ["main"],
  "local": false,
  "remote": {
    "urls": ["http://127.0.0.1:17659"]
  },
  "permissions": ["core:default", "default"]
}
```

- `windows` / `webviews`: glob patterns on **window/webview labels**. A capability with neither matches **nothing** (the resolver does `windows.iter().any(...)` / `webviews.iter().any(...)` on empty vectors → false). Always list exact labels. [S]
- `remote.urls`: array of strings parsed as **URLPattern** (always `tauri-utils::url::UrlPattern`; the `url-pattern` Cargo feature only affects `UrlScope` for `on_new_window`, not capability remote URLs). Empty pathname/search/hash are filled with `*`. [S]
- `local`: defaults to `true`; set `false` for remote-only capabilities (defense in depth). [S] (not separately runtime-tested; source is unambiguous).
- `permissions`: `"core:default"` plus app permissions (`"default"` or `"allow-<command>"`). Plugin permissions need their plugin prefix (`notification:default`, etc.).
- **Login WebView (`www.nio.cn`) must not match any capability** — do not use `"windows": ["*"]` anywhere. Give it a distinct label (`login-0`, `login-1`) and never list it.

### 7.2 URLPattern behavior (unit-tested against `tauri::utils::url::UrlPattern`)

| Pattern | `http://127.0.0.1:17659/` | `/tray.html?x=1` | `:12345/` | `localhost:17659/` | `127.0.0.1/` (no port) | `https://www.nio.cn/` |
|---|---|---|---|---|---|---|
| `http://127.0.0.1:17659` | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ |
| `http://127.0.0.1:*` | ✅ | ✅ | ✅ | ❌ | ✅ | ❌ |
| `http://127.0.0.1` | ❌ | ❌ | ❌ | ❌ | ✅ | ❌ |
| `http://127.0.0.1:17659/*` | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ |
| `http://localhost:*` | ❌ | ❌ | ❌ | ✅ | ❌ | ❌ |
| `http://*` | ❌ | ❌ | ❌ | ❌ | ✅ | ❌ |

- Exact origin `http://127.0.0.1:17659` matches **any path/query/hash** on that origin. [R] unit test
- Port wildcard `http://127.0.0.1:*` **is supported** and matches any port (including no port); it was also accepted in an actual capability file and the remote window's `ping` succeeded. [C][R]
- Beware `http://*` without `:*`: URLPattern treats the port as default (80), so it does **not** match `:17659`. [R] unit test
- `http://localhost:*` does not match `127.0.0.1` and vice versa.
- Wildcard host `http://*.tauri.app` does not match the apex domain (`tauri.app`); `https://*.tauri.app/*` cannot be tricked by `evil.com/.tauri.app/` (source tests). [S]

### 7.3 App commands from a remote page require an app ACL manifest

**Finding:** `core:default` commands work from a remote window as soon as a capability matches window + remote URL. **App-defined commands** (`generate_handler![...]`) do **not** — remote origins always go through ACL (`if plugin_command.is_some() || has_app_acl_manifest || !is_local`). [S] `tauri-2.13.1/src/webview/mod.rs:2226-2255`

Without an app ACL manifest, from the remote main window [R]:
- debug: `"ping not allowed. Plugin not found"`
- release: `"Command ping not allowed by ACL"`

To enable app commands:

1. `build.rs` — declare app commands so `tauri-build` autogenerates `allow-<cmd>` / `deny-<cmd>`:
   ```rust
   fn main() {
       let attributes = tauri_build::Attributes::new()
           .app_manifest(tauri_build::AppManifest::new().commands(&["ping"]));
       tauri_build::try_build(attributes).expect("failed to run tauri-build");
   }
   ```
   This generates `permissions/autogenerated/ping.toml` with `allow-ping` and `deny-ping`. There is **no** implicit default set for app commands (`default_permission: null`) — either reference `allow-ping` explicitly or define your own default set.
2. Define an app default set (optional but convenient): `permissions/default.toml`
   ```toml
   [default]
   description = "Default application permissions for the NIO Mate POC."
   permissions = ["allow-ping"]
   ```
   You can also author permissions manually in `permissions/*.toml` (`[[permission]] identifier = "allow-account-status"; commands.allow = ["account_status"]`).
3. Reference them in every capability that should reach those commands:
   ```json
   "permissions": ["core:default", "default"]
   ```
   (or list `"allow-account-status"`, etc.).

**Important side effect:** once an app ACL manifest exists (`has_app_manifest == true`), **local** origins (`tauri://localhost`) are also gated by ACL. In the probe, a local window with only `core:default` got `ping not allowed on window "appwin-noperm", ...` (debug) / `Command ping not allowed by ACL` (release). [R] So every local window that needs app commands must include the app permissions too.

### 7.4 Verified behavior matrix (debug and release)

| Window | Origin | Capability | `__TAURI_INTERNALS__` | `window.__TAURI__` | `invoke('ping')` | `invoke('plugin:app|version')` |
|---|---|---|---|---|---|---|
| `main` | `http://127.0.0.1:17999` | `windows:["main"]`, remote exact/wildcard, `core:default` + `default` | object + `invoke` fn + `isTauri: true` | `undefined` | `"pong"` | `"0.1.0"` |
| `login-probe` | `http://127.0.0.1:17999` | none | object + `invoke` fn + `isTauri: true` | `undefined` | debug: detailed `ping not allowed on window "login-probe" ... allowed on: [...]`; release: `Command ping not allowed by ACL` | debug: detailed; release: `Command plugin:app|version not allowed by ACL` |
| `appwin` | `tauri://localhost` | `windows:["appwin"]`, local, `core:default` + `default` | object + `invoke` fn | `undefined` | `"pong"` | — |
| `appwin-noperm` | `tauri://localhost` | `windows:["appwin-noperm"]`, local, `core:default` only | object + `invoke` fn | `undefined` | rejected (debug detailed / release ACL) | — |
| `main` (dynamic) | `http://127.0.0.1:18000` | added at runtime via `add_capability` for port 18000 | object + `invoke` fn | `undefined` | `"pong"` | `"0.1.0"` |

- `__TAURI_INTERNALS__` and `isTauri` are injected into **every** webview (including remote login windows and windows with no capability). `metadata.currentWindow.label` / `currentWebview.label` are populated. [R]
- `window.__TAURI__` is only injected when `app.withGlobalTauri: true` (default `false`); the probe left it false and got `undefined`. [R][S]
- Security must not rely on hiding globals: the ACL rejects IPC server-side. Still avoid injecting business shims into the login window (only inject on the `main`/`panel` builders, and guard by `location.origin`).
- In debug builds, rejection messages are verbose and list all windows/URLs allowed for the command — useful for diagnosis, but **do not leak these to end users**; map them to the contract's fixed Chinese errors in the command layer/shim (debug text includes window labels and capability names, not secrets).

### 7.5 Dynamic capability for the fallback port (recommended over wildcard)

The plan says port 17659 is preferred, with fallback to a random port if occupied. Since capability files are compile-time, an exact-origin capability would stop matching after a fallback. Two working options:

- **Option A — runtime capability (tight):** before creating the main/panel windows, add a capability for the actual origin. Verified [C][R]:
  ```rust
  use tauri::ipc::CapabilityBuilder;

  let port: u16 = 18000; // actual bound port
  let cap = CapabilityBuilder::new("main-dynamic")
      .local(false)
      .remote(format!("http://127.0.0.1:{port}"))
      .window("main")
      .permission("core:default")
      .permission("default"); // app permissions still come from the ACL manifest
  app.add_capability(cap)?; // Manager::add_capability; `dynamic-acl` is a default feature

  let url: tauri::Url = format!("http://127.0.0.1:{port}/")
      .parse()
      .map_err(tauri::Error::InvalidUrl)?;
  let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
      .visible(false)
      .build()?;
  ```
  The remote page at port 18000 successfully called `ping` → `"pong"` and `plugin:app|version` → `"0.1.0"`. [R]
  Note: `CapabilityBuilder` itself is passed to `add_capability` (it implements `RuntimeCapability`; there is no inherent `.build()` method). Keep runtime-only capability JSON out of `capabilities/` so tauri-build doesn't load it automatically (or restrict the build glob via `Attributes::capabilities_path_pattern`). [S]
- **Option B — wildcard in the capability:** `"urls": ["http://127.0.0.1:*"]`; accepted and worked. [C][R] Slightly broader (any loopback port can call IPC if a window with the label navigates there), but still label-scoped and limited to loopback. Use Option A if the threat model cares about other local processes on arbitrary ports; the navigation guard (`on_navigation`) is a separate, independent defense.
- The panel window can either be recreated after the port is known (recommended: create main/panel in `setup` after the supervisor reports the port) or also granted via runtime capability.

### 7.6 `WebviewUrl::External("http://127.0.0.1:<port>/")` vs `WebviewUrl::App("index.html")` (tauri://localhost)

| Aspect | External local HTTP (recommended by plan) | App custom protocol |
|---|---|---|
| Origin seen by JS | `http://127.0.0.1:17999` (exact, with port) | `tauri://localhost` (macOS; no port) [R] |
| Relative `fetch('./data.json')` | same-origin HTTP to server | 200 from embedded assets [R] |
| Absolute `fetch('/api/...')` | same-origin HTTP to server (404/API as usual) | **custom protocol serves embedded `index.html` with 200 for unknown paths** (SPA fallback); observed `200 <!doctype html>...` for `/api/missing`. [R] API calls would need absolute `http://127.0.0.1:<port>/...` URLs and server CORS for `Origin: tauri://localhost`. |
| Cookies / localStorage / IndexedDB | stored under `http://127.0.0.1:<port>` (default store or chosen profile) | stored under `tauri://localhost` (separate jar); server cookies not shared |
| Server origin checks (`Host`/`Origin`) | unchanged from Electron; `Origin: http://127.0.0.1:<port>` | server sees `Origin: tauri://localhost` (or possibly `null` for custom schemes on WebKit — [ ] confirm); existing same-origin checks would reject it without changes |
| CSP | server's `Content-Security-Policy` applies; Tauri does not rewrite it (`csp: null` in config) | Tauri can inject nonces/hashes into embedded HTML when `app.security.csp` is set; `csp: null` = none [S] |
| Capability | needs `remote.urls` + window label + app permission | needs window label (+ app permission if app manifest exists); local origin |
| Navigation guard | required (`on_navigation` origin check) | required too (external links/new windows) |
| New windows | `on_new_window` deny + open external via opener plugin | same |
| Offline/asset updates | served by local `nio-mated`; no rebuild needed | assets embedded at compile time; changing frontend requires rebuilding the binary |
| Initialization script | injected main frame before page scripts (shim) [S] | same |
| `tauri://` scheme & dev | unchanged in dev/release (`tauri://localhost`) | `tauri://localhost`; `use_https_scheme` changes to `https://tauri.localhost` on Windows/Android only |

**Conclusion:** keep `External` for the main window and panel so the existing server's same-origin model, relative fetches, CSP and cookies keep working, and because the custom protocol's SPA fallback silently answers 200 for unknown paths. Use `App` only for a pure-local splash/error page or offline fallback (with explicit capability for its label).

---

## 8. Window builder options, events, identifier & paths

### 8.1 Window options (builder ↔ `tauri.conf.json` `app.windows[]`)

`WindowConfig` is `#[serde(rename_all = "camelCase", deny_unknown_fields)]`; the JSON key is the camelCase form of the field. [S]

| Builder method | JSON key | Notes |
|---|---|---|
| `.inner_size(w, h)` | `width`, `height` | logical pixels |
| `.min_inner_size(w, h)` | `minWidth`, `minHeight` | main window 960×640 |
| `.resizable(false)` | `resizable` | |
| `.maximizable(false)` / `.minimizable(false)` / `.closable(false)` | `maximizable`, `minimizable`, `closable` | panel sets all false |
| `.decorations(false)` | `decorations` | panel; main keeps decorations + `titleBarStyle: "Overlay"` |
| `.transparent(true)` | `transparent` | required for vibrancy |
| `.shadow(false)` | `shadow` | panel (`hasShadow: false`) |
| `.always_on_top(true)` | `alwaysOnTop` | plus NSWindow level 101 |
| `.skip_taskbar(true)` | `skipTaskbar` | **no-op on macOS** [S] |
| `.visible(false)` | `visible` | panel starts hidden |
| `.focused(false)` | `focus` | note JSON key is `focus`, not `focused` [S] |
| `.focusable(bool)` | `focusable` | |
| `.visible_on_all_workspaces(true)` | `visibleOnAllWorkspaces` | panel |
| `.background_throttling(policy)` | `backgroundThrottling` | `"disabled"` / `"suspend"` / `"throttle"` [S] |
| `.effects(config)` | `windowEffects` | `{ effects: ["popover"], state: "followsWindowActiveState", radius: 12.0 }` [S] |
| `.title_bar_style(TitleBarStyle::Overlay)` | `titleBarStyle: "Overlay"` | main window parity (`hiddenInset`-like) |
| `.hidden_title(true)` | `hiddenTitle` | main window |
| `.traffic_light_position(pos)` | `trafficLightPosition: { "x": 18, "y": 19 }` | `LogicalPosition`; requires `titleBarStyle: Overlay` and `decorations: true` [S]; builder method exists [C] (probe did not call it) |
| `.initialization_script(js)` | — | main frame only; runs before page scripts [S] |
| `.initialization_script_for_all_frames(js)` | — | all frames — avoid for business shims |
| `.on_navigation(\|url\| -> bool)` | — | navigation guard; verified compiled, used in probe |
| `.on_new_window(\|url, features\| -> NewWindowResponse)` | — | `NewWindowResponse::Deny` verified compiled |
| `.on_page_load(\|window, payload\| ...)` | — | hook to run JS after load [S] |
| `.profile_identifier([u8; 16])` | — | data store isolation |
| `.incognito(true)` | `incognito` | non-persistent data store |
| `.data_directory(path)` | — | Windows/Linux only (unsupported on macOS) |
| `.user_agent("...")` | `userAgent` | needed if matching Chrome UA for NIO login; not a Chromium fingerprint [ ] |
| `.devtools(bool)` | — | debug builds only; `devtools` feature for release |

Config example for the main window parity (not compiled as config; field names from source [S]):

```json
"windows": [
  {
    "label": "main",
    "create": false,
    "width": 1180, "height": 790, "minWidth": 960, "minHeight": 640,
    "visible": false, "focus": false,
    "title": "NIO Mate",
    "titleBarStyle": "Overlay", "hiddenTitle": true,
    "trafficLightPosition": { "x": 18, "y": 19 },
    "transparent": true,
    "windowEffects": { "effects": ["sidebar"], "state": "followsWindowActiveState" }
  }
]
```

`create: false` means you build the window yourself (`WebviewWindowBuilder::new` or `from_config`) after the local server port is known. In the probe we set `"windows": []` and built everything in `setup`.

### 8.2 Window events and app lifecycle

- `Builder::on_window_event(|window, event| ...)` — `tauri::WindowEvent`:
  - `Focused(bool)` — verified compile; used for panel blur-hide. [C]
  - `CloseRequested { api }` — `api.prevent_close()` then `window.hide()` for main-window close-to-tray (method name verified [S] `CloseRequestApi::prevent_close`). Note: `WindowEvent::CloseRequested` is `#[non_exhaustive]`; destructure with `..`.
  - `Destroyed`, `Resized`, `Moved`, `ScaleFactorChanged`, `ThemeChanged`, `DragDrop`.
- `RunEvent` in `Builder::run(|app, event| ...)`:
  - `RunEvent::Reopen { has_visible_windows }` (macOS Dock click) → show main window (Electron `activate`). [S]
  - `RunEvent::ExitRequested { api, code }` → `api.prevent_exit()` for close-to-tray behavior; quit path calls `app.exit(0)` or sets an `isQuitting` flag. [S]
  - `RunEvent::Exit`, `WindowEvent { label, event }`, `MenuEvent`, `TrayIconEvent`. [S]
- Single instance: `tauri-plugin-single-instance` (2.5.5) provides the `second-instance` equivalent; not compiled here. [ ] The plugin's callback should show/focus the main window.
- `app.manage(state)` / `State<'_, T>` for shared state; commands are `#[tauri::command]` registered with `generate_handler!`.

### 8.3 Identifier and user data paths

Verified with `identifier: "local.niomate.app"` (no build or runtime validation rejection for the `.app` suffix) [C][R]:

| `app.path()` method | macOS path for `local.niomate.app` |
|---|---|
| `app_data_dir()` | `~/Library/Application Support/local.niomate.app` |
| `app_local_data_dir()` | `~/Library/Application Support/local.niomate.app` (same as data dir on macOS) |
| `app_config_dir()` | `~/Library/Application Support/local.niomate.app` (same on macOS) |
| `app_cache_dir()` | `~/Library/Caches/local.niomate.app` |
| `app_log_dir()` | `~/Library/Logs/local.niomate.app` [S] |

- Tauri does not create these directories automatically; create them before writing (`fs::create_dir_all` with `0700`).
- Electron's userData is `~/Library/Application Support/nio-mate` or `~/Library/Application Support/NIO Mate` (depends on `app.getName()`/`productName`). Migration must copy from those into `~/Library/Application Support/local.niomate.app` (plan §7.4). [ ]
- WKWebView cookies/localStorage live outside the app data dir, under `~/Library/WebKit/<bundle-id-or-process-name>/`; they are not in `Application Support/local.niomate.app`. The unbundled probe used `~/Library/WebKit/tauri-probe`; a bundled `.app` is expected to use `local.niomate.app` [ ] confirm after bundling.
- `productName` in `tauri.conf.json` sets the display name; `identifier` sets the bundle id and path component. Keeping `local.niomate.app` for bundle/sign identity should be possible; confirm against `scripts/sign-mac.mjs` designated requirement and Info.plist generation in Phase 2. [ ]

---

## 9. Phase 2 verification checklist mapping (what this scout settles vs leaves open)

### Settled by this scout

- [x] Tauri 2.13.1 builds with plain cargo (debug + release with `custom-protocol`), no CLI. Exact minimal config, build.rs, capability, icon and frontendDist requirements documented. Compile times recorded.
- [x] `profile_identifier` / `data_store_identifier` exist in Tauri 2.13.1/wry 0.58.2; macOS 14+; UUID format; silent fallback on <14; persistence across launches; isolation from default store; clear-cookie and remove-profile APIs.
- [x] `with_webview` semantics (async queued main thread), `PlatformWebview::inner()` / `ns_window()` types, safe cast, JS evaluation via Tauri and objc2.
- [x] `WKHTTPCookieStore` read/set/delete/clear; `NSHTTPCookie` fields including SameSite (`strict`/`lax`/`none`); session-only behavior; 400-day clamp; HttpOnly read-only; Electron `seedSiteCookie` equivalent; observer feasible with `define_class!` (and its retention requirement).
- [x] Tray builder (template icon, raw RGBA/PNG, left/right click, rect units, menu) and panel builder + NSWindow level/collection behavior + monitor work area + placement math + vibrancy.
- [x] Capability syntax for remote URLs, URLPattern behavior (exact origin, port wildcard, host wildcard), app ACL manifest requirement for remote app commands, behavior for unlisted windows and local windows, debug vs release error text, `__TAURI_INTERNALS__`/`__TAURI__`, dynamic `add_capability` for fallback ports.
- [x] `External` vs `App` differences (origin, fetch, SPA fallback, CSP, cookies).
- [x] Window options, Focused/CloseRequested/Reopen/ExitRequested APIs, identifier `local.niomate.app` paths.

### Still open for Phase 2 (not covered by this probe)

- [ ] Real `https://www.nio.cn/` login flow in WKWebView: SMS/password/NetEase captcha/Tongdun Black-Box acceptance with WebKit engine vs Chrome 131 UA; UA override; third-party frames; popups; downloads; permissions.
- [ ] `nio-account-info` parsing from real `getAllCookies` values; rotation/extended/unchanged detection across renewals; two-account partition switching and single-partition clearing against real cookies.
- [ ] Hidden-webview renewal semantics: does WKWebView load/execute timers when the window is hidden, occluded, or on another Space? Compare `BackgroundThrottlingPolicy::{Throttle, Disabled}`; does WebKit suspend network/timers?
- [ ] Immediate-quit durability: kill process right after login/Set-Cookie (no `flushStore` equivalent); measure.
- [ ] `SavedLogin.token` injection into `WKHTTPCookieStore` for real domain `.nio.cn` (Secure, SameSite=Lax) and server acceptance.
- [ ] Visual/interactive checks: panel level over full-screen apps and Spaces, focus-loss hide + 350 ms tray debounce, vibrancy `Sidebar`/`Popover` rendering with existing React CSS, Liquid Glass on macOS 26/27, tray icon appearance in light/dark menu bar, multi-monitor placement.
- [ ] Tray icon actual click events and menu item actions (probe only created the icon and queried rect/template).
- [ ] `on_page_load` / initialization-script shim timing for `window.nioAccount` / `window.nioTray` (must be present before first React module evaluation; verify on remote pages).
- [ ] `tauri-plugin-single-instance`, `notification` (click callbacks), `autostart`, `opener`, `window-state` behavior and permissions.
- [ ] Packaging: `.app` bundle/Info.plist/`icon.icns`, codesign with stable designated requirement, notarization, Dock/`LSUIElement` behavior, `tauri build` CLI in CI vs manual bundling.
- [ ] macOS 13 or earlier: custom data store unsupported; decide whether to require 14+ or implement a safe fallback.

---

## 10. Risks and pitfalls summary

1. **Profile API crash before first webview (macOS 27.0).** `app.fetch_profile_identifiers()` / `app.remove_profile()` called before any WKWebView exists crashed with SIGSEGV inside WebKit (`WebsiteDataStore::fetchAllDataStoreIdentifiers` → `WTF::RunLoop::dispatch`). Create/keep a webview first (or delay until after the first window). [R]
2. **Async cookie/data-store callbacks need the store retained.** Dropping `Retained<WKWebsiteDataStore>` before the completion handler fires means the callback never runs. Store it in main-thread state (or leak for process-lifetime objects). [R]
3. **Remote app commands need an app ACL manifest.** Listing the window + remote URL is insufficient for `generate_handler!` commands. Add `AppManifest::commands([...])` + `allow-*`/`default` app permission + capability reference. Enabling the manifest also gates local windows. [C][R][S]
4. **Port fallback breaks compile-time exact-origin capabilities.** Add a runtime capability for the actual port (verified) or use `http://127.0.0.1:*` (verified) — do not assume `http://127.0.0.1:17659` survives a random port.
5. **`http://*` does not match `:port`.** URLPattern treats omitted port as default 80. Use `http://127.0.0.1:*` or an explicit port. [R]
6. **Silent data-store fallback on macOS <14.** wry uses `defaultDataStore` with no error. Set `minimumSystemVersion: "14.0"` and fail closed on older OS.
7. **WebKit 400-day cookie expiry clamp.** Cookie injection beyond 400 days is clamped. [R]
8. **No public HTTPOnly property key for cookie creation.** Can read `isHTTPOnly`, cannot set it via `cookieWithProperties:`. Electron seeding doesn't set it; keep it that way or seed via HTTP header. [S]
9. **Observer not retained; observer class is `MainThreadOnly` (`!Send`).** Keep it in a `thread_local!` or main-thread state; debounce reentrant cookie writes. [C][R][S]
10. **`with_webview` runs before page load if called right after `build()`.** JS evaluation sees `about:blank`; use `on_page_load` or poll readiness. [R]
11. **`tray.rect()` right after creation is a placeholder.** Use `TrayIconEvent::Click.rect` (physical, top-left) or query after layout. [R]
12. **`background_throttling` uses a non-public KVC key on WKPreferences (macOS 14+).** Hidden login renewal may still be throttled/suspended by WebKit; measure before relying on it. [S][ ]
13. **No Tauri CLI.** No `.app` bundle, signing, notarization, `beforeBuildCommand`, or icon conversion; `tauri::generate_context!` embeds `frontendDist` at macro-expansion time. Plan CI (install CLI) or a manual bundling script. [C][S]
14. **`skip_taskbar` is a no-op on macOS.** Dock visibility needs activation policy / `LSUIElement` handling (Electron hides Dock via `app.dock.hide()` if used; check current Electron code). [S][ ]
15. **WKWebView ≠ Chromium.** UA string can be overridden, but UA-CH/fingerprint/WebKit behavior differ; Tongdun/NetEase may reject. This is the Phase 2 go/no-go gate from the migration plan, not something Tauri config can solve.
16. **Cookie/localStorage migration from Electron is not possible.** Expect one re-login or token injection; Electron partition data lives in Chromium storage.

---

## Appendix A — Probe project reference (scratch, outside repo)

`/tmp/tauri-probe` (all snippets in this guide were compiled there):

```
/tmp/tauri-probe/
├── Cargo.toml              # tauri 2.13.1 + tray-icon/image-png/macos-private-api, window-vibrancy 0.9.0, objc2 0.6.5...
├── Cargo.lock              # exact resolved versions (§1.1)
├── build.rs                # AppManifest::new().commands(&["ping"])
├── tauri.conf.json         # identifier local.niomate.probe, frontendDist ./dist, macOSPrivateApi true, min macOS 14.0
├── capabilities/
│   ├── main.json           # windows ["main"], remote http://127.0.0.1:17999, core:default + default
│   ├── panel.json          # windows ["panel"], same
│   ├── appwin.json         # windows ["appwin"], local, core:default + default
│   └── appwin-noperm.json  # windows ["appwin-noperm"], local, core:default only
├── permissions/default.toml # [default] permissions = ["allow-ping"]
├── icons/                  # RGBA PNGs (icon.png, 32x32, 128x128, 128x128@2x, icon-tray.png)
├── dist/                   # index.html, data.json, noperm.html
├── server.py               # local test HTTP server (port arg; default 17999)
└── src/
    ├── main.rs             # modes: main / app / tray / panel / cookies / runtime + URLPattern unit tests
    ├── tray.rs             # TrayIconBuilder + events + rect/template checks
    ├── panel.rs            # panel builder + NSWindow level/collection behavior + effects + with_webview + eval + monitor placement
    ├── cookies.rs          # WKHTTPCookieStore read/create/set/delete/clear + observer + profile_identifier window
    └── runtime.rs          # runtime modes: full, read, clear, profiles, dynport, cookieprops, directfetch, fetchonly, removeonly
```

`/tmp/tauri-minimal` — minimal plain-cargo project used for the cold build timing (29.3 s).

Useful commands used during the scout (do not run against the real 17659 service):

```bash
cd /tmp/tauri-probe
cargo build                                        # debug (dev) build
cargo build --release --features custom-protocol   # production-like
cargo test -- --nocapture                          # URLPattern matching table (§7.2)

# runtime (start local server on a free port; 17659 was occupied by NIO-Dash during the scout)
python3 server.py 17999 &
PROBE_MODE=runtime PROBE_RUNTIME_MODE=full target/debug/tauri-probe
PROBE_MODE=runtime PROBE_RUNTIME_MODE=read  target/debug/tauri-probe
PROBE_MODE=runtime PROBE_RUNTIME_MODE=clear target/debug/tauri-probe
PROBE_MODE=runtime PROBE_RUNTIME_MODE=profiles target/debug/tauri-probe
PROBE_PORT=18000 PROBE_MODE=runtime PROBE_RUNTIME_MODE=dynport target/debug/tauri-probe
PROBE_MODE=panel target/debug/tauri-probe          # hidden panel; set PROBE_SHOW=1 to show
PROBE_MODE=tray  target/debug/tauri-probe          # creates tray icon; kill after a few seconds
```

Note (historical scout observation): during the scout, TCP 17659 was already listening (NIO-Dash), so the probe used 17999/18000. The real app should keep 17659 as the fixed port and use `add_capability` if it falls back.

## Appendix B — Source files consulted (for follow-up reading)

- `tauri-2.13.1/src/webview/webview_window.rs` — builder methods, `data_store_identifier`/`profile_identifier`, `with_webview`, `ns_window`, `eval`.
- `tauri-2.13.1/src/webview/mod.rs` — `PlatformWebview`, `on_message` ACL check (lines ~2150-2260), `is_local_url`, `eval`.
- `tauri-2.13.1/src/ipc/authority.rs` — `Origin::matches`, `resolve_access`, debug error text.
- `tauri-2.13.1/src/ipc/capability_builder.rs` — `CapabilityBuilder`, `RuntimeCapability`.
- `tauri-2.13.1/src/ipc/mod.rs` / `manager/webview.rs` — initialization scripts (`__TAURI_INTERNALS__`, `isTauri`, metadata, invoke key).
- `tauri-2.13.1/src/tray/mod.rs` — `TrayIconBuilder`, `TrayIconEvent`, `TrayIcon` methods.
- `tauri-2.13.1/src/window/mod.rs` — `Monitor::work_area`, `EffectsBuilder`, `ns_window`.
- `tauri-2.13.1/src/vibrancy/macos.rs` — `Effect` → `NSVisualEffectMaterial` mapping.
- `tauri-2.13.1/src/app.rs` — `WindowEvent`, `RunEvent`, `CloseRequestApi`, `ExitRequestApi`, `fetch_profile_identifiers`, `remove_profile`.
- `tauri-2.13.1/src/path/desktop.rs` — app dirs.
- `tauri-2.13.1/src/image/mod.rs` — `Image::new_owned`, `from_bytes` feature gate.
- `tauri-runtime-wry-2.14.0/src/lib.rs` — `with_webview` dispatch, getter blocking, `skip_taskbar` macOS no-op, profile helpers.
- `tauri-runtime-wry-2.14.0/src/monitor/macos.rs` — `work_area` from `NSScreen.visibleFrame`.
- `wry-0.58.2/src/wkwebview/mod.rs` — data store selection, `background_throttling` KVC, `fetch/remove_data_store`.
- `tauri-utils-2.11.1/src/acl/{capability.rs,resolved.rs}` — capability fields, remote URL parsing, empty windows matching.
- `tauri-utils-2.11.1/src/url.rs` — `UrlPattern` parsing/matching.
- `tauri-utils-2.11.1/src/config.rs` — `WindowConfig` (camelCase), `MacConfig.minimum_system_version`, `macos_private_api`, `WindowEffectsConfig`, `BackgroundThrottlingPolicy`.
- `tauri-build-2.8.1/src/{lib.rs,acl.rs}` — `AppManifest`, feature allowlist check, generated files.
- `tauri-codegen-2.8.1/src/{context.rs,image.rs}` — icon/frontendDist requirements, dev/custom-protocol.
- `tray-icon-0.27.0/src/platform_impl/macos/mod.rs` — template icons, `get_tray_rect` physical conversion.
- `tao-0.38.0/src/platform_impl/macos/monitor.rs` — `monitor_from_point` (CG bounds), scale factor.
- `objc2-web-kit-0.3.2/src/generated/{WKHTTPCookieStore,WKWebsiteDataStore,WKWebsiteDataRecord,WKWebView}.rs`.
- `objc2-foundation-0.3.2/src/generated/NSHTTPCookie.rs`, `src/{array,set,dictionary,uuid}.rs`.
- `objc2-app-kit-0.3.2/src/generated/NSWindow.rs` — levels, collection behavior, `setLevel`.
- `window-vibrancy-0.8.1/src/{lib.rs,macos/mod.rs}`, `window-vibrancy-0.9.0`.
- `electron/nio-account.ts:155-167` — `seedSiteCookie` parity.
