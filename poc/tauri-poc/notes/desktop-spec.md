# NIO Mate Phase 2 POC — Desktop Behavior Specification

Status: implementation-ready POC spec (derived from the frozen Electron implementation and Phase 1 contracts)
Worktree: `/Users/kale/NIO-Mate-poc` on branch `feat/tauri-poc`
Baseline sources: `electron/nio-account.ts`, `electron/tray-panel.ts`, `electron/tray.ts`, `electron/main.ts`, `electron/preload.ts`, `electron/tray-preload.ts`, `scripts/nio-session.ts`, `scripts/tray-panel.test.ts`, `scripts/nio-login.ts`, `scripts/mystery-box-blackbox.ts`, `src/lib/window-state.ts`, `docs/contracts/desktop-ipc.md`, `docs/contracts/session-format.md`, `docs/contracts/files.md`, `fixtures/session/vectors.json`, `docs/rust-tauri-migration-plan.md` §3.4, §7.1–7.3, §13, `package.json`, `scripts/local-crypto.ts`, `scripts/paths.ts`, `scripts/app-server.ts`, `scripts/sign-mac.mjs`, `electron/status.ts`, `src/lib/tray-display.ts`, `src/TrayPanel.tsx`.

This file is the single POC notes artifact. It does not modify POC source or the main repository. All Chinese strings below are exact frozen UI/error strings and must be emitted verbatim.

---

## 0. Quick reference constants

| Name | Value | Source |
|---|---|---|
| Login site URL | `https://www.nio.cn/` | `electron/nio-account.ts:14` |
| Login cookie name | `nio-account-info` | `electron/nio-account.ts:15` |
| Accepted cookie domains (after stripping one leading `.`) | `nio.cn`, `www.nio.cn` | `electron/nio-account.ts:18` |
| Allowed top-level navigation hosts | `https://` + hostname matching `/(^|\.)nio\.(cn|com)$/` | `electron/nio-account.ts:35` |
| Login window size | `1200 x 825` | `electron/nio-account.ts:26` |
| Login window title | `蔚来官网登录 · www.nio.cn` | `electron/nio-account.ts:26` |
| Interactive login timeout | `5 * 60_000` ms (300 s) | `electron/nio-account.ts:42` |
| Hidden renewal timeout | `30_000` ms (30 s) | `electron/nio-account.ts:42` |
| Hidden renewal settle delay | `8000` ms after `loadURL` resolves | `electron/nio-account.ts:68-72` |
| Persistent login partitions | `persist:nio-plus-account` (index 0), `persist:nio-plus-alternate` (index 1) | `electron/nio-account.ts:88` |
| Session file | `<userData>/nio-session.enc` | `electron/nio-account.ts:86` |
| Local key file | `<userData>/session.key` (base64 of 32 random bytes, mode 0600) | `scripts/local-crypto.ts` |
| Native login device file | `<userData>/login-device.json` | `electron/nio-account.ts:144` |
| Auto-renew timer | `setInterval(..., 60_000)`; `start()` runs `renew()` immediately | `electron/nio-account.ts:278-280` |
| `NioSession` timing | `LEAD_MS = 10 min`, `CHECK_MS = 6 h`, `BACKOFF_MS = 5 min` | `scripts/nio-session.ts:48-50` |
| Tray panel width / default height / gap | `342` / `470` / `6` | `electron/tray-panel.ts:20-22` |
| Tray panel edge margin | `8` px horizontal, `8` px bottom | `electron/tray-panel.ts:102-104` |
| Tray panel height floors | resize min `220`, computed max floor `240` | `electron/tray-panel.ts:104,190-191` |
| Tray panel debounce | `350` ms (`lastHiddenAt`) | `electron/tray-panel.ts:134` |
| Tray update interval | `30_000` ms | `electron/tray.ts:138` |
| Main window default / min | `1180 x 790` / `960 x 640` | `src/lib/window-state.ts:28-29` |
| Local app server | `127.0.0.1:17659`, fallback to OS-assigned random port on `EADDRINUSE` | `electron/main.ts:446-459`, `scripts/app-server.ts:1020-1040` |
| Electron app identity | `name: nio-mate`, `productName: NIO Mate`, `build.appId: local.niomate.app`, version `2.0.0`, category `public.app-category.utilities` | `package.json` |
| Stable ad-hoc signing requirement | `=designated => identifier "local.niomate.app"` | `scripts/sign-mac.mjs` |
| Default captcha id | `7dbe434c7764491daa9aea89c26f4836`, script `https://cstaticdun.126.net/load.min.js`, default type `netease` | `docs/contracts/desktop-ipc.md` §2.4.5 |

---

## 1. Invariants and non-goals

1. **React source zero diff.** `src/` and `apps/web/` must not change. The bridge must be synchronously present before the first page script runs, because `src/main.tsx:7-8` reads `window.nioAccount` at module evaluation time:
   - `const App = window.nioAccount ? lazy(() => import("./Desktop")) : lazy(() => import("./App"));`
   - `if (window.nioAccount) document.documentElement.classList.add("desktop");`
   A missing or async bridge loads the browser app or crashes at `src/Desktop.tsx:11` / `src/TrayPanel.tsx:12` (`window.nioAccount!`, `window.nioTray!`).
2. **Login WebView has zero business IPC.** No POC/application initialization script, no `window.nioAccount`, no `window.nioTray`, no Tauri commands/capabilities, no preload, no `dangerousRemoteDomainIpcAccess`, no third-party frame access. This applies to both interactive login and hidden renewal. **Verified Tauri/wry behavior note**: Tauri/wry itself injects framework bootstrap user scripts (observed `user_scripts_count=9`, including `window.__TAURI_INTERNALS__`) into every webview; the POC adds none, and every business `invoke` from the login window must be ACL-rejected (see §8 O4).
3. **Two isolated persistent stores rotate per account.** A new account never overwrites the old session or old store until the new login is captured, validated, and committed. Failure leaves the old account intact.
4. **All Chinese error/status strings are frozen** (see §3.10, §6.6). The main process never puts tokens, cookies, passwords, raw vehicle IDs, or profiles into error strings. Renderer `cleanError` only strips the Electron prefix `Error invoking remote method .*?: Error: `.
5. **POC scope is verification, not production rewrite.** The POC must produce PASS/FAIL evidence for the matrix in §8 and an ADR for D1, D2, D4, D5. Where WKWebView cannot meet a requirement, the fallback is the Chromium sidecar (or, only if the sidecar budget also fails, an Electron login helper); do not trade login reliability for “pure Tauri”.
6. **Deferred parity items** (notifications click, window state, menu shortcuts, autostart, single instance, external links, userData migration) are specified in §9 so Phase 5 can implement them without re-deriving behavior.

---

## 2. Login window and website session

All behavior in this section comes from `electron/nio-account.ts` unless noted.

### 2.1 `visitSite(isolated, prior?)` window construction

| Property | Value | Notes |
|---|---|---|
| URL | `https://www.nio.cn/` | Loaded once with `win.loadURL(SITE)`. |
| Mode | `interactive = !prior` | Interactive login: `prior` omitted. Hidden renewal: `prior` is the current `WebLogin`. |
| Size | `width: 1200`, `height: 825` | Fixed in both modes. |
| Show | `show: interactive` | Interactive: visible. Renewal: hidden (`show: false`). |
| Title | `蔚来官网登录 · www.nio.cn` | Both modes. |
| `webPreferences.session` | The selected isolated partition session | `persist:nio-plus-account` or `persist:nio-plus-alternate`. |
| `webPreferences.sandbox` | `true` | |
| `webPreferences.contextIsolation` | `true` | |
| `webPreferences.nodeIntegration` | `false` | |
| `webPreferences.backgroundThrottling` | `false` | Required so hidden renewal page JS/timers run. |
| `webPreferences.preload` | none | This is the no-IPC guarantee: no preload script is attached. |
| Window events | `win.once("closed", () => finish(null))` | Closing the interactive window resolves `null`; `signIn` maps that to `已取消登录`. |
| WebContents events | `will-navigate`, `will-redirect`, `did-navigate` | See §2.2 and §2.3. |

Tauri/WKWebView mapping notes:
- Create a hidden or visible `WKWebView` bound to the chosen `WKWebsiteDataStore(forIdentifier:)`; attach it to an offscreen/visible `NSWindow` so loading and timers run. Verify that a hidden window does not throttle page JS; `backgroundThrottling: false` is a functional requirement for renewal, not a cosmetic setting.
- Do not inject any initialization script or bridge into this WebView or any of its subframes.
- WKWebView has no `flushStore`; see R1–R2 in §8 for the persistence test and mitigation.

### 2.2 Navigation guard, popups, downloads, permissions

1. **Top-level navigation and redirects.** For both `will-navigate` and `will-redirect`:
   ```
   const url = new URL(target);
   if (url.protocol !== "https:" || !/(^|\.)nio\.(cn|com)$/.test(url.hostname)) event.preventDefault();
   ```
   - Allowed examples: `https://www.nio.cn/...`, `https://app.nio.com/...`, `https://gateway-front-external.nio.com/...`, `https://palm.nio.com/...`, `https://foo.nio.cn/...`.
   - Blocked examples: `http://www.nio.cn/...` (non-HTTPS), `https://evil.com/...`, `https://nio.cn.evil.com/...`, `https://evilnio.com/...` (needs start-of-string or `.` immediately before `nio`), `https://www.nio.cn.evil.com/...`.
   - The guard applies to top-level navigations/redirects only; subresource loads (scripts, iframes, XHR, images, WebSockets) are governed by the page and TLS/ATS, not this guard. The POC must record which third-party subresources the real login page needs (§8/G2).
   - Malformed targets: if URL parsing fails, deny navigation (fail closed).
   - In WKWebView, implement equivalent policy in `decidePolicyForNavigationAction` and `decidePolicyForNavigationResponse` (redirects). The same host/protocol predicate applies.
2. **Popups.** `win.webContents.setWindowOpenHandler(() => ({ action: "deny" }))`. Every `window.open`, `target="_blank"`, and popup is denied. In WKWebView, `WKUIDelegate.createWebViewWithConfiguration` returns `nil`. This must not break the login component (verify in P2/P4).
3. **Downloads.** For both partitions, `isolated.on("will-download", event => event.preventDefault())`. No download starts, no save dialog appears. In WKWebView, cancel downloads in the navigation/download delegate.
4. **Permissions.** For both partitions, `isolated.setPermissionRequestHandler((_contents, _permission, callback) => callback(false))`. Every permission request is denied (camera, microphone, notifications, geolocation, clipboard, etc.). In WKWebView, deny `requestMediaCapturePermissionFor` and all `WKUIDelegate` permission prompts.
5. **Page error handling.**
   - `did-navigate` with `status >= 400` → `finish(null, "蔚来官网暂时无法访问（HTTP " + status + "）")`.
   - `loadURL` rejection → `finish(null, "无法打开蔚来官网，请检查网络连接")`.
   - `cookies.get` rejection during settle read → `finish(null, "读取官网会话失败")`.
   - Window closed before settling → `finish(null)`.

### 2.3 Lifecycle, timers, and settle semantics

```
const interactive = !prior;
deadline = setTimeout(() => finish(null, "官网响应超时，请稍后重试"),
                      interactive ? 5 * 60_000 : 30_000);
```

- The deadline starts when `visitSite` creates the window, before `loadURL`. It covers page load plus any settle wait.
- `finish(login, error?)` is idempotent (`settled` guard). It clears `deadline` and `settleTimer`, removes the `cookies.changed` listener, destroys the window if not destroyed, then rejects with `new Error(error)` or resolves `login`.
- **Interactive login (`prior` absent):** `show: true`. No settle timer. It resolves when a valid changed `nio-account-info` cookie arrives, or `null`/error on close, timeout, HTTP error, or load failure. On `null`, `signIn` throws `已取消登录`.
- **Hidden renewal (`prior` present):** `show: false`. After `loadURL` resolves, if still not settled:
  ```
  settleTimer = setTimeout(() => {
    isolated.cookies.get({ url: SITE, name: COOKIE })
      .then(cookies => finish(cookies.map(readLogin).find(Boolean) ?? null))
      .catch(() => finish(null, "读取官网会话失败"));
  }, 8000);
  ```
  - A cookie change event that passes §2.4 settles immediately and clears the settle timer.
  - If no qualifying change event fired within 8 s after load, the settle read resolves with the first parseable `nio-account-info` cookie for `https://www.nio.cn/` (or `null` if none). It does **not** apply the “unchanged from prior” filter; `NioSession.refresh` decides whether that login is rotated/extended/unchanged.
  - If the deadline (30 s) fires first, the result is timeout error.
  - After `visitSite` returns a login for renewal, `signIn`/renewal caller flushes cookies (`isolated.cookies.flushStore()`) before returning to `NioSession` (renewal callback does `if (login) await isolated.cookies.flushStore()`).
  - The hidden window is destroyed before the promise resolves, so it never lingers and never steals focus.

### 2.4 Cookie change filtering (`onCookie`)

Listener: `isolated.cookies.on("changed", onCookie)` with signature `(event, cookie, cause, removed)`.

```
if (removed) return;
const login = readLogin(cookie);
if (!login || (login.expiresAt && login.expiresAt <= Date.now())) return;
if (login.token === prior?.token && login.expiresAt === prior.expiresAt) return;
finish(login);
```

`readLogin(cookie)`:
```
if (cookie.name !== "nio-account-info") return null;
const domain = cookie.domain?.replace(/^\./, "") ?? "";
if (!["nio.cn", "www.nio.cn"].includes(domain)) return null;
return parseWebLogin(cookie.value, cookie.expirationDate);
```

Exact consequences:
- Removed cookies are ignored (no logout-on-delete during login).
- Accepted domains after stripping one leading dot: `nio.cn`, `.nio.cn`, `www.nio.cn`, `.www.nio.cn`. Rejected: `app.nio.cn`, `nio.com`, `.nio.com`, `evil.nio.cn`, `nio.cn.evil.com`, empty/undefined.
- Expiry filter: if parsed `expiresAt` is non-null and `<= Date.now()`, ignore. A `null` expiry (session cookie or no parseable expiry) is accepted.
- Unchanged filter: if `login.token === prior?.token && login.expiresAt === prior.expiresAt`, ignore. For interactive login `prior` is `undefined`, so this never matches a valid token.
- `cause` is not inspected. Any non-removal change (explicit set, overwrite, etc.) is considered.
- Because WKWebView's `WKHTTPCookieStoreObserver.cookiesDidChange(in:)` only signals “something changed” and does not provide per-cookie cause/removal flags, the Tauri port must snapshot cookies before/after, diff by `(name, domain, path)` and `(value, expiresDate)` to synthesize added/changed/removed, ignore removals, and then run the same `readLogin` + expiry + unchanged filters. This diff must be documented in POC evidence.

### 2.5 Partition rotation and clearing

Two persistent partitions are created once in `installAccount`:

| Index | Electron partition | Tauri data store identifier |
|---|---|---|
| 0 | `persist:nio-plus-account` | fixed UUID, proposed `79792360-8720-5926-ae16-02009e82ee7a` (UUIDv5 of `nio-mate.account` in `NAMESPACE_DNS`) |
| 1 | `persist:nio-plus-alternate` | fixed UUID, proposed `2b95be6d-e324-5849-a95d-f0608c4c837b` (UUIDv5 of `nio-mate.alternate` in `NAMESPACE_DNS`) |

- The proposed UUIDs are deterministic and must be frozen as constants in POC code and evidence. Any change after first login loses that store's cookies.
- Both partitions receive the deny-all permission handler and `will-download` preventDefault.
- `clearSite(isolated)` is exactly:
  ```
  await isolated.clearStorageData();
  await isolated.cookies.flushStore();
  ```
  In WKWebView: remove all `WKWebsiteDataStore.allWebsiteDataTypes()` for that store and delete all cookies in its `WKHTTPCookieStore`, then verify both are empty. Clearing one store must not touch the other store or the default store.
- **New partition selection rule** (used by both `signIn` and `nativeLogin`):
  ```
  const partition = previous && !previous.partition ? 1 : 0;
  ```
  - No previous login → partition `0`.
  - Previous partition `0` or legacy `undefined` → partition `1`.
  - Previous partition `1` → partition `0`.
- **Renewal partition selection:** `partitions[prior.partition ?? 0]`. Legacy `undefined` renews in partition `0`; the next new login then goes to partition `1`.
- **`signIn(previous)` sequence:**
  1. Select `partition` by the rule above.
  2. `clearSite(partitions[partition])` before opening the window.
  3. `visitSite(isolated)` interactive (5 min deadline).
  4. If `login` is `null`, throw `已取消登录`. (New store was cleared; old store and old session untouched.)
  5. `await isolated.cookies.flushStore()`.
  6. `commitLogin(previous, login, partition)`.
- **`commitLogin(previous, login, partition, seed?)` sequence:**
  1. Optionally `await seed(isolated)` (native login only; §2.6).
  2. Create `staged = new NioSession(async () => null, () => {})`.
  3. `staged.restore(previous)`; `staged.connect({ ...login, partition })`.
  4. `await loadCars(staged)` — calls `discoverVehicles(staged)`. If discovery throws, `staged.vehicleError = "读取车辆列表失败，请检查网络及账号车辆权限后重试。签到和订单可单独使用。"` and returns; it does **not** abort the commit. `setCars` sets `vehicleError = cars.length ? "" : "账号下未找到可用车辆"`.
  5. `await account.renewing` — wait for any in-flight renewal.
  6. `await opts.beforeSwitch()` — wait for in-flight fetch/checkin/welfare/stock-watch/server write to finish (§2.8).
  7. `account.commit(staged.login)` — encrypts and writes `nio-session.enc`, then restores the live session.
  8. `account.vehicleError = staged.vehicleError`.
  9. `finally`: if `account.login?.partition !== partition`, `clearSite(isolated)`. This clears the new store when the commit failed or the live session still points elsewhere. On success `account.login.partition === partition`, so the new store is kept.
  10. After `try/finally` (only when no exception propagated): if `previous`, `clearSite(partitions[previous.partition ?? 0])`. This clears the old store only after a successful commit.
- **Failure guarantee:** any failure before step 7 (cancel, timeout, HTTP error, network error, exception in seed/vehicle discovery/beforeSwitch/renewal wait) leaves the old `account.login`, old `nio-session.enc`, and old partition store intact. Only the new partition is cleared (step 9). The old partition is not cleared because step 10 is skipped on exception.
- **Logout sequence:** `await account.renewing` → `await opts.beforeSwitch()` → `account.disconnect()` (`commit(null)` deletes `nio-session.enc` via `rmSync(file, { force: true })` and restores `null`) → `await Promise.all(partitions.map(clearSite))` (both stores cleared). Logout does not require a prior login.
- **Concurrent switch guard:** `beforeSwitch` in `electron/main.ts` loops while any of `isFetchRunning().all`, `currentCheckin()`, `currentWelfare()`, `isStockWatchRunning()`, `serverHandle.isWriting()` is active.

### 2.6 `seedSiteCookie` (native SMS/password login only)

Called inside `commitLogin`'s seed callback before the staged session is connected; then `isolated.cookies.flushStore()`.

```
const value = encodeURIComponent(JSON.stringify({
  token: login.token,
  token_type: login.tokenType ?? "Bearer",
  type: "login",
  brand: "nio",
  avatar: "",
  nike_name: "",
  account_id: login.userId,
}));
const expirationDate = login.expiresAt
  ? Math.floor(login.expiresAt / 1000)
  : Math.floor(Date.now() / 1000) + 604800;
await isolated.cookies.set({
  url: "https://www.nio.cn/",
  domain: ".nio.cn",
  path: "/",
  name: "nio-account-info",
  value,
  expirationDate,
  secure: true,
  sameSite: "lax",
});
```

- Exact JSON keys and order: `token`, `token_type`, `type`, `brand`, `avatar`, `nike_name`, `account_id`.
- `token_type` defaults to `"Bearer"`. `expiresAt` is epoch ms; `expirationDate` is epoch seconds floored; if `expiresAt` is null, now + 604800 s (7 days).
- Cookie attributes: name `nio-account-info`, domain `.nio.cn`, path `/`, secure `true`, sameSite `lax`, HttpOnly not set (defaults false), url `https://www.nio.cn/`.
- Electron requires lowercase `sameSite: "lax"`; Tauri/WKWebView must set the equivalent `NSHTTPCookieSameSiteLax` value and verify enumeration.
- Round-trip: `parseWebLogin(decodeURIComponent(value), expirationDate)` must return the same token/userId and the min of `expiresAt` and cookie expiry.

### 2.7 SavedLogin shape and commit semantics

```
WebLogin  = { token: string; expiresAt: number | null; userId: string; partition?: 0 | 1 }
SavedLogin = WebLogin & {
  deviceId: string; profile: string; cars: NioCar[];
  vehicleId: string | null; lastRenewedAt: number | null;
}
NioCar = { id: string; name: string; model?: string }
```

`NioSession.connect(login)`:
- `same = login.userId ? login.userId === this.current?.userId : login.token === this.current?.token`.
- `profile = login.userId ? sha256(login.userId).hex.slice(0, 24) : randomUUID()`.
- `next = { deviceId: randomUUID().replaceAll("-", ""), profile, cars: [], vehicleId: null, lastRenewedAt: null, ...(same ? this.current : null), ...login }`.
  - Same account preserves prior `deviceId`, `cars`, `vehicleId`, `lastRenewedAt`; new account resets them.
  - `...login` always overwrites `token`, `expiresAt`, `userId`, `partition`.
  - `SavedLogin.deviceId` is a 32-char lowercase hex session id, distinct from the native login device id in `login-device.json`.
- `setCars(cars, selected?)`: `wanted = selected ?? current.vehicleId`; `vehicleId = cars.find(c => c.id === wanted)?.id ?? (cars.length === 1 ? cars[0].id : null)`; persists and sets `vehicleError = cars.length ? "" : "账号下未找到可用车辆"`.
- `commit(login)`: `save(login)` then `restore(login)`.
- `save(null)` deletes `nio-session.enc` (`rmSync(file, { force: true })`).
- `save(login)` loads/creates `session.key`, encrypts `JSON.stringify(login)` with AES-256-GCM JSON v2 envelope, writes atomically.
- Startup restore: if `nio-session.enc` exists, read, `loadOrCreateLocalKey`, `decryptLocal`:
  - success → `account.restore(JSON.parse(data) as SavedLogin)`.
  - decrypt returns `null` and `isLegacySessionPayload(payload)` → `vehicleError = "旧版会话已停用，请重新登录蔚来账号（只会进行一次）"`, file preserved.
  - otherwise → `vehicleError = "读取已保存的会话失败，请重新登录"`.
  - exception → same `读取已保存的会话失败，请重新登录`.
- **Contract change to honor in POC (session-format §4/§5):** if ciphertext exists but `session.key` is missing, corrupt, or not 32 bytes, the target behavior is to error and preserve both files, never silently regenerate and overwrite the key. Electron's current `loadOrCreateLocalKey` silently regenerates; the POC must document whether it keeps Electron behavior or implements the frozen target behavior, and must not lose the key/ciphertext pair during migration.

### 2.8 `interacting` lock, action dispatch, and renewal loop

`runAction(action, id)` order:
1. `status` → return `account.status()` (always available, no lock, no events).
2. `send-code` → return `requestLoginCode(input)` (always available, no lock, no events).
3. If `interacting` → throw `账号操作正在进行`.
4. `refresh` → `if (await account.refresh(true)) opts.onChanged(); return account.status();`. `refresh` is checked against the lock but does not set it; `NioSession.pending` deduplicates concurrent refreshes.
5. `native-login` → set `interacting = true`; run `nativeLogin(previous, input)`; reset in `finally`.
6. All other actions set `interacting = true` for the duration, reset in `finally`:
   - `login` → `signIn(previous)`.
   - `logout` → wait renewal + `beforeSwitch`, `disconnect`, clear both partitions.
   - `vehicles` (requires `previous`) → `loadCars(account)` (calls `beforeSwitch` if target is `account` before `setCars`).
   - `select` (requires `previous` and `previous.cars.some(c => c.id === id)`) → `beforeSwitch`, `account.setCars(previous.cars, id)`.
   - Anything else, or `vehicles`/`select` without previous or invalid id → throw `请登录后选择账号下的车辆`.
7. After a successful mutation, compare `previous?.profile !== account.login?.profile || previous?.vehicleId !== account.login?.vehicleId`; call `opts.onChanged(changed ? status : undefined)` and return `status`.
   - `nativeLogin` also calls `opts.onChanged(status)` directly before returning, so a native login can invoke `onChanged` twice (once inside `nativeLogin`, once in `runAction`). POC should preserve observable behavior or record the duplicate as an intentional deviation in the ADR.

`onChanged(selection?)` in `electron/main.ts`:
- `fs.mkdirSync(getDataDir(), { recursive: true })`.
- `trayController?.update()` and `trayPanelController?.notify()`.
- If `activeSession()` exists, reschedule vehicle (immediate), checkin, welfare, and arm change schedule.
- If `selectionChanged` (the argument is defined): send `nio:command` with `("selection", selection)` to the main window. Otherwise send `nio:data-updated`.

Auto-renew:
- `timer = setInterval(() => void renew(), 60_000)`.
- `start()` runs `renew()` immediately.
- `renew()` returns immediately if `interacting` or no `account.login`. Otherwise captures `before = account.status().message`; if `await account.refresh()` returns true, appends fetch log slot `system`, level `success`, message `蔚来官网已更新会话`; else if the status message changed, appends slot `system`, level `info`, current message.
- `NioSession.refresh(force)` exact decision logic:
  - If no current login → false.
  - If `pending` exists → return it.
  - If `!force && (now < retryAfter || (!rejected && now < nextCheck))` → false.
  - `retryAfter = now + BACKOFF_MS`.
  - Call `renew(prior)`; on resolve:
    - If `prior.token !== current?.token` or `prior.profile !== current.profile` (concurrent switch) → false.
    - If `login && prior.userId && login.userId !== prior.userId` → `message = "官网账号已切换，请重新登录"`, false.
    - `rotated = login && login.token !== prior.token`.
    - `extended = login && prior.expiresAt && (login.expiresAt ?? 0) > prior.expiresAt`.
    - If `!login || (!rotated && (!extended || rejected)) || (login.expiresAt && login.expiresAt <= now)`:
      - `expired = rejected || (prior.expiresAt && prior.expiresAt <= now)`.
      - `message = expired || !login ? "官网会话需要重新登录" : "官网暂未签发新凭据"`.
      - `nextCheck = prior.expiresAt && !expired ? Math.min(prior.expiresAt, now + CHECK_MS) : now + CHECK_MS`.
      - If `expired || !login`, `retryAfter = nextCheck`.
      - false.
    - Else: `next = { ...current, ...login, userId: login.userId || prior.userId, lastRenewedAt: now }`; save; current = next; `message = ""`; `rejected = false`; `nextCheck = next.expiresAt ? next.expiresAt - LEAD_MS : now + CHECK_MS`; true.
  - On reject: if `prior.token === current?.token`, `message = "官网续期暂时失败，稍后自动重试"`; false.
  - `finally`: `pending = null`.
- `restore(login)` sets `nextCheck = login?.expiresAt ? login.expiresAt - LEAD_MS : Date.now() + CHECK_MS`, `retryAfter = 0`, `rejected = false`, `message = ""`, `vehicleError = ""`.
- `NioSession.request(send)` retries once on `NioAuthError` after forcing refresh; see `scripts/nio-session.ts:161-186`. POC only needs this if it exercises real API calls; keep semantics if ported.

### 2.9 Native login gateway and Black-Box (`scripts/nio-login.ts`, `scripts/mystery-box-blackbox.ts`)

`nativeLogin(previous, input)`:
1. Select partition via `previous && !previous.partition ? 1 : 0`; `clearSite(isolated)`.
2. `deviceIdentity()` reads `<userData>/login-device.json`; if `deviceId` and `terminal` are both truthy, reuse; otherwise generate:
   - `deviceId = <4 random chars>-<23 random chars>`, chars from `abcdefghijklmnopqrstuvwxyz0123456789`.
   - `terminal = JSON.stringify({ name: "otherH5", model: "other" })` (a JSON **string**, not an object).
   - Best-effort `writeFileAtomic`; failure only affects this run.
3. `blackbox = await getLoginBlackbox().catch(() => "")`.
   - `getLoginBlackbox(20_000)` calls `getMysteryBoxBlackbox({ appName: "nio_h5_login", pageUrl: "https://www.nio.cn/", mobile: false, timeoutMs: 20_000 })`.
   - In Electron, `electronBlackbox` opens a hidden `1280 x 800` window in non-persistent partition `mystery-box`, sets desktop UA `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36`, optionally sets `nio-token-c` on `.nio.com` (from `currentAccessToken()`), loads the page, and executes the Tongdun loader: `window._fmOpt = { partner: "nio", appName, fpHost: "https://palm.nio.com", success }`, then loads `https://palm.nio.com/static/fm.js?t=<hours>`. Timeout `timeoutMs + 15_000`. Non-Electron uses `playwright-core` Chromium. Manual override `NIO_MYSTERY_BOX_BLACKBOX` returns immediately.
   - Black-Box is acquired fresh per login; it is not reused across calls and does not touch the login partition.
4. `common = { mobile, countryCode, deviceId, terminal, blackbox }`.
   - SMS: `loginWithSms({ ...common, code })` → `POST https://gateway-front-external.nio.com/moat/1100518/n/a/user/access/h5/login?hash_type=sha256`, JSON body `{ origin_app_id: "1100518", country_code, mobile, device_id, terminal, verification_code, authentication_type: "mobile_verification_code", classifier: "login" }`.
   - Password: `loginWithPassword({ ...common, password })` → first `GET .../n/a/user/access/encrypt_key?hash_type=sha256`, then `POST .../n/a/user/access/mobile/login?hash_type=sha256` with `application/x-www-form-urlencoded` body `{ origin_app_id, country_code, mobile, device_id, terminal, password_e, key_id, authentication_type: "password" }`.
   - Headers: `Accept`, `Accept-Language: zh-CN,zh;q=0.9`, `Origin: https://www.nio.cn`, `Referer: https://www.nio.cn/`, `User-Agent` (same desktop UA), `Black-Box` when non-empty.
   - Password preprocessing: first char of password selects a pepper from the 10-entry table by `Math.abs(charCodeAt(0) % 10)`; `hashPassword = SHA3-256(password + pepper)` encoded UTF-8; `encryptPasswordWithKey` performs RSA-OAEP with label hash SHA3-256 and MGF1 SHA-256 (non-standard hybrid; Node helper or custom Rust with fixed vectors; do not block migration on Rust `rsa` defaults).
   - `extractNioLogin` checks `body.data` keys `login_info`, `account_login_info`, `account_info`, `user_info`, then `data`; token from `token ?? access_token ?? accessToken`; userId from `account_id ?? userId ?? user_id ?? accountId`; expiry from `expires_at ?? expire_time ?? expiresAt ?? expires` (seconds if `< 1e11`, else ms), else `expires_in` (relative seconds), else JWT `exp`; tokenType from `token_type`.
5. Build `payload = { token, expiresAt, userId, tokenType }`; `commitLogin(previous, payload, partition, seed)` where `seed` calls `seedSiteCookie` then `flushStore`.
6. `status = account.status(); opts.onChanged(status); return status`.

`sendLoginCode`:
- `POST https://gateway-front-external.nio.com/moat/1100518/n/a/user/access/verification_code?hash_type=sha256`, JSON body `{ mobile, country_code, classifier: "login", captcha_id?, captcha_ticket?, captcha_type? }`; `captcha_type` defaults to `"netease"` when a captcha is provided.
- Mobile validation: country code `86` requires `/^1\d{10}$/`; other country codes `/^\d{5,15}$/`; whitespace and hyphens removed first.
- Success `result_code === "success"` → `{ ok: true, requireCaptcha: false, code, message: "验证码已发送" }`.
- `require_captcha` → `{ ok: false, requireCaptcha: true, captchaId?, code, message }` using `data.captcha_id`.
- Other codes → mapped message (see §3.10/contract §2.4.3). Timeout default 20 s per request.
- `NioNativeLoginInput.captcha` is retained in the bridge type for compatibility but `nativeLogin` does not use it; captcha is only passed through `sendLoginCode`.

### 2.10 No-IPC requirement (normative)

The login WebView (visible or hidden) and all its subframes must satisfy all of:
- No `window.nioAccount`, no `window.nioTray`, no `window.__TAURI__`, and no business Tauri command access. Tauri/wry's own bootstrap scripts inject `window.__TAURI_INTERNALS__` (observed; `user_scripts_count=9`), but every attempted business `invoke` must be ACL-rejected.
- No preload or POC/application initialization script injected (Tauri/wry framework bootstrap scripts are framework-injected, not application-injected; recorded in evidence).
- No Tauri capability granting commands to the login window label or to remote origins other than the main window's exact local HTTP origin.
- No `dangerousRemoteDomainIpcAccess` / equivalent remote-domain IPC permission for `nio.cn` or `nio.com`.
- Attempting a business `invoke`/`postMessage` from the login WebView fails or is rejected (observed ACL rejection in debug and release); it cannot read `AccountStatus`, select cars, log out, or trigger tray actions.
- The main window and tray panel retain their bridges; the login WebView is created per visit and destroyed at finish.

---

## 3. `parseWebLogin` exact algorithm and frozen vectors

### 3.1 Algorithm (`scripts/nio-session.ts:20-46`)

Input: `value: string` (cookie value), optional `cookieExpiry` (Electron `Cookie.expirationDate`, seconds; may be `undefined`/`null`).

1. **Decode and parse JSON** inside `try`:
   - `decoded = decodeURIComponent(value)` using JS `decodeURIComponent` semantics:
     - Percent-decode `%XX` UTF-8 sequences; `+` is not converted to space.
     - Malformed `%` sequence (e.g. `%ZZ`, incomplete) throws → return `null`.
     - Result must be valid UTF-8; invalid sequences throw → return `null`.
   - `info = JSON.parse(decoded)` as object. Parse failure or non-object primitive → return `null`.
2. **Token:**
   - `token = info.access_token ?? info.accessToken ?? info.token` using nullish coalescing only (`null`/`undefined` are skipped; `""`, `0`, `false` are not skipped).
   - Must be a string and match `/^[\w.~+/-]{16,8192}={0,2}$/`.
     - `\w` is ASCII `[A-Za-z0-9_]`; do not use Unicode word classes in Rust.
     - Body chars allowed: `A-Z a-z 0-9 _ . ~ + / -`; body length 16..8192; trailing `=` count 0..2; total length 16..8194.
   - Otherwise return `null`.
3. **Expiry initial value:**
   - Raw candidate `info.expires_at ?? info.expire_time ?? info.expiresAt`.
   - `epochMs(value)`:
     - Coerce like JS `Number(value)` (finite; `null` → 0; `""` → 0; booleans → 0/1; numeric strings accepted; non-numeric → NaN; arrays/objects per JS coercion).
     - If not finite or `<= 0` → `null`.
     - If `< 1e11` → treat as epoch seconds and multiply by 1000; otherwise treat as epoch milliseconds. `1e11` itself is milliseconds.
4. **JWT override:**
   - Split token by `.`. Only if there are exactly 3 parts:
     - Base64url-decode `parts[1]` leniently (Node `Buffer.from(part, "base64url")`: accepts URL-safe and standard base64, ignores invalid characters, tolerates missing padding).
     - Decode bytes as UTF-8 (invalid bytes become replacement characters, which typically fail JSON parse).
     - `JSON.parse` and read `exp`; apply `epochMs(exp)`.
     - If that returns non-null, replace `expiresAt`. On any decode/parse failure or missing/invalid `exp`, keep the previous `expiresAt`.
   - 2-part or 4+-part tokens are not decoded.
   - JWT `exp` is used only for scheduling renewal; validity is decided by NIO servers.
5. **Cookie expiry minimum:**
   - `end = epochMs(cookieExpiry)`.
   - If `end` is non-null and (`expiresAt` is null or `end < expiresAt`), set `expiresAt = end`.
   - `0`, negative, non-numeric, `undefined`, `null` cookie expiry are ignored.
6. **User id:**
   - `userId = String(info.user_id ?? info.userId ?? info.account_id ?? "")`.
   - JS `String` coercion: number → decimal string; boolean → `"true"`/`"false"`; missing/null → `""`; object/array per JS `String` (e.g. `[object Object]`); `null` is skipped by `??`, not converted to `"null"`.
7. **Return** `{ token, expiresAt, userId }` (no `partition` field). Any exception anywhere → `null`.

### 3.2 Rust port checklist

- Read the fixture file directly in a unit test and assert every case in `fixtures/session/vectors.json#parseWebLogin` (26 cases). Do not hand-copy expected values.
- Implement a JS-compatible `decode_uri_component` (strict percent/UTF-8, `+` preserved), JS-compatible `Number()` coercion for expiry fields, and ASCII-only token regex.
- Preserve `??` semantics (empty string is not skipped) and `String()` coercion for `userId`.
- Lenient base64url decoding for JWT payload must never panic; any failure keeps the pre-JWT expiry.
- Verify boundary values: token length 15/16/8192/8193, trailing `=` 0/1/2/3, expiry `0`, negative, `99999999999` (seconds), `100000000000` (ms), `1e11`, numeric strings, `null`/missing, cookie expiry smaller/larger/zero/millisecond.
- The same parser must be used by the login window capture path, the settle read, the renewal path, and the sidecar module (sidecar gets its own copy so Phase 6 can delete `scripts/`).

### 3.3 Frozen vectors (`fixtures/session/vectors.json`, `parseWebLogin`)

`expected: null` means the function returns `null`. `cookieExpiry` is the second argument.

| # | Case name | Value summary | cookieExpiry | Expected |
|---|---|---|---|---|
| 1 | `access_token_wins_over_aliases` | `access_token` + `accessToken` + `token`, `user_id:"u-1"`, `expires_at:1900000000` | null | `{ token:"token-access-0123456789", expiresAt:1900000000000, userId:"u-1" }` |
| 2 | `accessToken_fallback` | `accessToken` + `token`, `expiresAt:1900000000000`, `userId:"u-2"` | null | `{ token:"token-camel-0123456789", expiresAt:1900000000000, userId:"u-2" }` |
| 3 | `token_fallback_and_account_id` | `token`, `account_id:"acct-3"`, `expire_time:1800000000` | null | `{ token:"token-plain-0123456789", expiresAt:1800000000000, userId:"acct-3" }` |
| 4 | `missing_user_identity_is_empty_string` | `token` only | null | `{ token:"token-plain-0123456789", expiresAt:null, userId:"" }` |
| 5 | `expires_at_seconds` | `expires_at:1900000000` | null | `{ token:"token-plain-0123456789", expiresAt:1900000000000, userId:"" }` |
| 6 | `expires_at_milliseconds` | `expires_at:1900000000000` | null | `{ token:"token-plain-0123456789", expiresAt:1900000000000, userId:"" }` |
| 7 | `expire_time_fallback_when_expires_at_null` | `expires_at:null`, `expire_time:1800000000` | null | `{ token:"token-plain-0123456789", expiresAt:1800000000000, userId:"" }` |
| 8 | `expiresAt_fallback` | `expires_at:null`, `expire_time:null`, `expiresAt:1850000000` | null | `{ token:"token-plain-0123456789", expiresAt:1850000000000, userId:"" }` |
| 9 | `expires_at_zero_is_null` | `expires_at:0` | null | `{ token:"token-plain-0123456789", expiresAt:null, userId:"" }` |
| 10 | `expires_at_non_numeric_is_null` | `expires_at:"abc"` | null | `{ token:"token-plain-0123456789", expiresAt:null, userId:"" }` |
| 11 | `jwt_exp_overrides_expires_at` | 3-part JWT with `exp:1900000000`, `expires_at:1700000000`, `user_id:"jwt-user"` | null | `{ token:"eyJhbGciOiJub25lIn0.eyJleHAiOjE5MDAwMDAwMDAsInN1YiI6InUifQ.sig", expiresAt:1900000000000, userId:"jwt-user" }` |
| 12 | `jwt_malformed_payload_keeps_expires_at` | JWT payload base64url of `not-json`, `expires_at:1700000000` | null | `{ token:"eyJhbGciOiJub25lIn0.bm90LWpzb24.sig", expiresAt:1700000000000, userId:"" }` |
| 13 | `jwt_non_numeric_exp_keeps_expires_at` | JWT `exp:"not-a-number"`, `expires_at:1700000000` | null | `{ token:"eyJhbGciOiJub25lIn0.eyJleHAiOiJub3QtYS1udW1iZXIiLCJzdWIiOiJ1In0.sig", expiresAt:1700000000000, userId:"" }` |
| 14 | `jwt_missing_exp_keeps_expires_at` | JWT payload has no `exp`, `expires_at:1700000000` | null | `{ token:"eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1In0.sig", expiresAt:1700000000000, userId:"" }` |
| 15 | `jwt_two_parts_not_decoded` | 2-part token, `expires_at:1700000000` | null | `{ token:"eyJhbGciOiJub25lIn0.eyJleHAiOjE5MDAwMDAwMDB9", expiresAt:1700000000000, userId:"" }` |
| 16 | `cookie_expiry_min_seconds` | `expires_at:1900000000` | `1800000000` | `{ token:"token-plain-0123456789", expiresAt:1800000000000, userId:"" }` |
| 17 | `cookie_expiry_min_milliseconds` | `expires_at:1900000000000` | `1800000000000` | `{ token:"token-plain-0123456789", expiresAt:1800000000000, userId:"" }` |
| 18 | `cookie_expiry_used_when_token_has_no_expiry` | no expiry field | `2000000000` | `{ token:"token-plain-0123456789", expiresAt:2000000000000, userId:"" }` |
| 19 | `cookie_expiry_larger_keeps_token_expiry` | `expires_at:1900000000` | `2000000000` | `{ token:"token-plain-0123456789", expiresAt:1900000000000, userId:"" }` |
| 20 | `cookie_expiry_zero_is_ignored` | `expires_at:1900000000` | `0` | `{ token:"token-plain-0123456789", expiresAt:1900000000000, userId:"" }` |
| 21 | `uri_encoded_cookie_value` | percent-encoded JSON with `access_token:"encoded-token-0123456789"`, `user_id:"enc-user"`, `expires_at:1900000000` | null | `{ token:"encoded-token-0123456789", expiresAt:1900000000000, userId:"enc-user" }` |
| 22 | `invalid_token_with_space` | `access_token:"invalid token"` | null | `null` |
| 23 | `invalid_token_too_short` | `access_token:"short"` | null | `null` |
| 24 | `invalid_token_character` | `access_token:"token@0123456789"` | null | `null` |
| 25 | `invalid_uri_escape` | `"%ZZ"` | null | `null` |
| 26 | `invalid_json` | `"not-json"` | null | `null` |

Related frozen vectors in the same file that the POC should also assert if it derives profile or injects cookies:
- `profile.cases`: `user-1` → `c6c289e49e9c05b214586038`; `fixture-user-42` → `564662667b7ce15b91f7dbc6`; rule `sha256(userId).hex.slice(0,24)`.
- `vehicleKey.cases`: `(c6c289e49e9c05b214586038, vehicle-1)` → `55a9ba452fda01959a6639e7`; `(564662667b7ce15b91f7dbc6, car-one)` → `db53efbc1216241a0e3ac5fe`.
- `shapes.loginDevice`: `{ deviceId: "k3x9-a1b2c3d4e5f6g7h8i9j0k1l", terminal: "{\"name\":\"otherH5\",\"model\":\"other\"}" }`.
- `shapes.savedLogin`: token `vector-token-0123456789`, expiresAt `1900000000000`, userId `user-1`, deviceId `k3x9-a1b2c3d4e5f6g7h8i9j0k1l`, profile `c6c289e49e9c05b214586038`, cars `[{ id:"vehicle-1", name:"ET5", model:"ET5" }]`, vehicleId `vehicle-1`, lastRenewedAt `null`, partition `0`.
- Electron envelope vector (`key` base64 `AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=`, fixed IV/tag/data, plaintext `{"token":"vector-token-0123456789","profile":"profile-vector","vehicleId":"vehicle-vector"}`) must round-trip if POC implements the session file format.

---

## 4. Tray icon and tray panel

### 4.1 Tray controller (`electron/tray.ts`, `electron/status.ts`)

- **Icon resolution:** try `path.join(__dirname, "icons", "trayTemplate.png")`, then `path.join(app.getAppPath(), "electron", "icons", "trayTemplate.png")`; if found, `nativeImage.createFromPath`, `img.setTemplateImage(true)`. Otherwise use embedded PNG data URL and also `setTemplateImage(true)`. Build script copies `electron/icons/*` (including `trayTemplate.png` and `trayTemplate@2x.png`) to `electron-dist/icons/`.
  - Tauri: bundle `trayTemplate.png` and `trayTemplate@2x.png` (template naming/`icon_as_template(true)`); verify light/dark menu bar rendering.
- **Tooltip:** `"NIO Mate"` initially, then `status.tooltip` (multiline: `NIO Mate`, `菜单栏：<title>`, optional `电量 <n>%`, `续航 <n> km`, `换电/服务记录 <n> 条`, vehicle poll line, change poll line, last vehicle fetch line, last change fetch line).
- **Title (macOS):** `tray.setTitle(status.title)`. `status.title = buildTrayTitle(parseTrayDisplay(env.NIO_TRAY_DISPLAY), data)`: default fields `soc,range`; fields `soc`, `range`, `actual_range`, `vehicle_state`, `mileage`, `orders`; joined with ` · `; no data → `蔚来`; vehicle state labels `0 未知`, `1 行驶中`, `2 已驻车`, `3 充电中`, `4 换电中`; integer SOC as `<n>%`, fractional with one decimal.
- **Refresh:** `update()` immediately at creation and every `30_000` ms. `update()` rebuilds the menu, reads `envFile` (`config.env`) and `dataDir` (`vehicle.json`, `last-fetch.json`, `last-fetch-change.json`, `change.json`). Errors are logged and swallowed.
- **Menu items (exact order and labels):**
  1. `status.title` — disabled.
  2. separator.
  3. `立即刷新（车辆 + 换电）` — click → `refreshMenu()`: `await onRefresh()` (in main: POST `http://127.0.0.1:<port>/api/fetch-now`), catch logs `[tray] refresh failed`, `finally update()`.
  4. `打开看板` — click → `onShowWindow()` (shows/focuses main window).
  5. separator.
  6. `车辆拉取：<reasonLabel> · <fmtPollSec(intervalSec)>` — disabled.
  7. `换电拉取：每 <fmtPollSec(changePollSec)>` — disabled.
  8. separator.
  9. `退出` — click → `onQuit()` (sets `isQuitting = true` then `app.quit()`).
  - `fmtPollSec(sec)`: `sec % 3600 === 0` → `<sec/3600> 小时`; else `sec % 60 === 0` → `<sec/60> 分钟`; else `<sec> 秒`.
  - `reasonLabel` comes from `getVehiclePollInfo(env, dataDir)` (`day`/`night`/`driving`/`fota` labels, e.g. `day` in tests with default config).
- **Platform behavior:**
  - macOS: do not call `tray.setContextMenu(menu)` (no persistent menu). `right-click` → `tray.popUpContextMenu(currentMenu)`.
  - non-macOS: `tray.setContextMenu(menu)`; left click opens main window (no panel).
- **Click behavior:**
  ```
  tray.on("click", (_event, bounds) => {
    if (process.platform === "darwin" && opts.onTogglePanel) {
      if (opts.isPanelVisible?.()) opts.onHidePanel?.();
      else opts.onTogglePanel(bounds);
      return;
    }
    opts.onShowWindow();
  });
  tray.on("right-click", () => { if (currentMenu) tray.popUpContextMenu(currentMenu); });
  ```
  `main.ts` creates the panel controller only on `process.platform === "darwin"`.
- **Destroy:** clear 30 s timer, `tray.destroy()`.

### 4.2 Panel window (`electron/tray-panel.ts`)

`BrowserWindow` options:

| Option | Value |
|---|---|
| `width` / `height` | `342` / `470` (`PANEL_WIDTH`, `DEFAULT_HEIGHT`) |
| `show` | `false` (shown after positioning) |
| `frame` | `false` |
| `transparent` | `true` |
| `backgroundColor` | `"#00000000"` |
| `resizable` | `false` |
| `movable` | `false` |
| `minimizable` | `false` |
| `maximizable` | `false` |
| `fullscreenable` | `false` |
| `skipTaskbar` | `true` |
| `alwaysOnTop` | `true` |
| `hasShadow` | `false` |
| `roundedCorners` | `false` |
| `title` | `"NIO Mate"` |
| `webPreferences.contextIsolation` | `true` |
| `webPreferences.nodeIntegration` | `false` |
| `webPreferences.sandbox` | `true` |
| `webPreferences.preload` | `tray-preload.cjs` (Tauri: tray-page initialization script only) |
| `webPreferences.backgroundThrottling` | `true` |

After creation:
```
win.setAlwaysOnTop(true, "pop-up-menu");
win.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
```
- Tauri mapping: create a hidden transparent frameless panel window; set native `NSWindow.level` to the pop-up-menu level (`NSPopUpMenuWindowLevel`, 101) and collection behavior to join all Spaces plus full-screen auxiliary (`canJoinAllSpaces | fullScreenAuxiliary`, and verify it appears over full-screen apps and on every Space). If Tauri/wry does not expose the level or behavior, use `objc2` native glue. Verify with a full-screen app and multiple Spaces.
- `backgroundThrottling: true` matches Electron (panel timers may throttle when hidden; it is only visible while open).
- **Blur hide:**
  ```
  win.on("blur", () => {
    if (!win || win.isDestroyed()) return;
    if (win.webContents.isDevToolsOpened()) return;
    hide();
  });
  ```
  In Tauri: on `WindowEvent::Focused(false)`, hide unless DevTools are open. `hide()` records `lastHiddenAt` and calls hide only if currently visible.
- **Navigation/security:** `setWindowOpenHandler(() => ({ action: "deny" }))`; `will-navigate` blocks any target whose `new URL(target).origin !== origin()`; `origin() = "http://127.0.0.1:" + opts.port()`. Same-origin navigation allowed. Load `${origin}/tray.html`.
- **Port wait:** `waitForPort()` loops up to 60 times, 100 ms apart (max ~6 s), returns first `opts.port() > 0`; otherwise throws `本地服务尚未启动`. `ensureWindow()` awaits it before creating/returning the window.
- **Load failure:** if `loadURL` throws, log `[tray-panel] 无法加载面板页面`, destroy window, set `win = null`, rethrow. Next tray click retries.
- **Show sequence (`show(bounds)`):** `ensureWindow()` → set `anchor = bounds` → `place(bounds)` → `panel.show()` → `panel.focus()` → `panel.webContents.send("nio:tray:refresh")`. Errors are caught by `toggle` and logged `[tray-panel] show failed`.
- **Destroy:** remove IPC handler/listener, destroy window, null it.

### 4.3 Positioning (`place(bounds)`)

Inputs: `bounds` = tray icon rectangle (`Electron.Rectangle`), `display = screen.getDisplayMatching(bounds)`, `area = display.workArea`, `[width, height] = win.getSize()` (current size, which may have been changed by `resize` IPC).

```
x = Math.round(bounds.x + bounds.width / 2 - width / 2);
x = Math.max(area.x + 8, Math.min(x, area.x + area.width - width - 8));
y = Math.round(bounds.y + bounds.height + 6);
maxHeight = Math.max(240, area.y + area.height - y - 8);
if (height > maxHeight) win.setBounds({ x, y, width, height: maxHeight });
else win.setBounds({ x, y, width, height });
```

- Horizontal: center panel on tray rect, clamp to work area with 8 px margin. If the work area is narrower than `width + 16`, `max < min`; the outer `Math.max(area.x + 8, ...)` wins and places the panel at `area.x + 8` (may overflow right edge).
- Vertical: panel top is `6` px below tray rect bottom. `maxHeight` is at least `240` even if less space remains (may overflow bottom).
- Uses the display matching the tray rect, not the primary display.
- Height after a previous `resize` is preserved across hide/show; only clamped down if it exceeds current `maxHeight`.
- Tauri: use monitor `work_area` (logical vs physical coordinate conversion must be verified; TrayIconEvent rect is in physical pixels on macOS with scaling; convert consistently to logical/window coordinates and record the conversion in evidence).

### 4.4 Hide, toggle, and 350 ms debounce

- `hide()`: if window exists, not destroyed, and `win.isVisible()`, set `lastHiddenAt = Date.now()` then `win.hide()`. If already hidden, do not update `lastHiddenAt`.
- `toggle(bounds)`:
  ```
  if (win && !win.isDestroyed() && win.isVisible()) { hide(); return; }
  if (Date.now() - lastHiddenAt < 350) return;
  void show(bounds).catch(err => console.error("[tray-panel] show failed", err));
  ```
  - First ever click: `lastHiddenAt = 0`, so it shows.
  - Clicking the tray icon while the panel is visible calls `onHidePanel()` from the tray controller (hides and sets `lastHiddenAt`), not `toggle`.
  - Blur hide sets `lastHiddenAt`; the tray click that follows within 350 ms is ignored, so the panel stays hidden (prevents the “blur then immediately reopen” flicker).
  - A click at `>= 350` ms after hide shows the panel again.
  - `lastHiddenAt` is not set on show failure.
- `isVisible()`: `Boolean(win && !win.isDestroyed() && win.isVisible())`.
- `notify()`: if window exists, not destroyed, and visible, send `nio:tray:refresh`.

### 4.5 `resize` IPC clamp (`onMessage`, action `"resize"`)

Requirements:
- Window must exist and not be destroyed; payload must be `typeof === "number"` and `Number.isFinite`; otherwise silently ignore (no error, no reply).
- `area = screen.getDisplayMatching(anchor ?? win.getBounds()).workArea`; `top = win.getBounds().y`.
- `maxHeight = Math.max(240, area.y + area.height - top - 8)`.
- `height = Math.max(220, Math.min(Math.ceil(payload), maxHeight))`.
- Keep current `x` and `width`; set `{ x, y: top, width, height }`.
- Consequences: minimum 220; maximum is at least 240 (even if less space remains, max is 240); fractional values round up; only height changes.

### 4.6 Panel routing, actions, and events

| Bridge method | Transport | Action | Payload | Behavior |
|---|---|---|---|---|
| `close()` | `send("nio:tray", ...)` | `close` | none | `hide()`. |
| `open(page?)` | `send` | `open` | `page?: string` | `hide()`, then `onShowWindow(typeof payload === "string" ? payload : undefined)`. Main shows/focuses window and sends `nio:command(page)`. Tray panel login entry uses `open("account")`. |
| `refresh()` | `invoke("nio:tray", ...)` | `refresh` | none | POST `${origin}/api/fetch-now`; then send `nio:tray:refresh`; return `TrayActionResult`. |
| `checkin()` | `invoke` | `checkin` | none | POST `${origin}/api/fetch-checkin` with header `X-NIO-Checkin: submit`; then send refresh; return result. |
| `welfare()` | `invoke` | `welfare` | none | POST `${origin}/api/welfare/refresh`; then send refresh; return result. |
| `selectCar(id)` | `invoke` | `select` | vehicle id string | Non-string → `{ ok:false, error:"车辆参数无效" }`; `await onSelectCar(id)` (main: `account?.select(id)`); success → send refresh, `{ ok:true }`; failure → `{ ok:false, error: err.message || "切换车辆失败" }`. |
| `quit()` | `send` | `quit` | none | `onQuit()`: `isQuitting = true`, `app.quit()`. |
| `resize(height)` | `send` | `resize` | finite number | §4.5 clamp. Invalid payload silently ignored. |
| `onRefresh(cb)` | local event | none | none | Subscribe `nio:tray:refresh` (no args); return unsubscribe function (`ipcRenderer.off`). |

- `runJson(route, init)` normalization:
  - Parse JSON body best-effort (`{}` on failure).
  - If `!res.ok || body.ok === false` → `{ ok:false, error: body.error ?? "请求失败 (" + res.status + ")" }`.
  - Else → `{ ok:true }` (other response fields dropped).
  - Fetch exception → `{ ok:false, error: err.message || "请求失败" }`.
- `onInvoke` source check: `isFromPanel(event)` = window exists/not destroyed AND `event.sender === win.webContents` AND `event.senderFrame === win.mainFrame` AND `new URL(sender.getURL()).origin === origin()`. Failure → throw `请从状态栏面板操作` (rejected promise).
- `onMessage` source check: same `isFromPanel`; failure → silent return (no throw, no action).
- Unknown invoke action → `{ ok:false, error:"未知操作" }`.
- `ipcMain.handle("nio:tray", onInvoke)` and `ipcMain.on("nio:tray", onMessage)` share the channel name.
- Events sent to panel: `nio:tray:refresh` on show, after each refresh/checkin/welfare/select action (even if the action failed), and when `notify()` is called while visible. Main calls `notify()` from `onDataUpdated` (server data change) and `onChanged` (account change).
- Panel rendering/refresh behavior (`src/TrayPanel.tsx`): fetches `GET /api/tray?_=<ts>` on mount, on `nio:tray:refresh`, and every 30 s; calls `bridge.resize(scrollHeight + 2)` whenever `board` or `toast` changes; toast auto-hides after ~2600 ms; errors fall back to `操作失败` or `result.error`.
- Panel data spec (`scripts/tray-panel.test.ts`): empty data dir yields `ok: true`, `loggedIn: false`, `soc: null`, `locked: null`, `checkedIn: false`, `claimable: 0`, `vehicleReason: "day"`, `vehicleIntervalSec: 1800`, `changeIntervalSec: 86400`, `logs: []`; aggregates vehicle/checkin/welfare (credit from center); stale `checkin.json` whose `run_day` is not today is ignored; time helpers `trayFmtDuration(1800)="30 分钟"`, `trayFmtDuration(86400)="24 小时"`, `trayFmtDuration(45)="45 秒"`, `trayFmtDuration(null)="—"`, `trayRelativeTime` and `trayUntil` boundaries.

---

## 5. Origin, bridge, IPC, and capabilities

### 5.1 `window.nioAccount` (main window only)

Exposed synchronously by `contextBridge.exposeInMainWorld("nioAccount", bridge)` in `electron/preload.ts`. Types in `src/lib/nio-account.ts`:

```ts
interface NioCar { id: string; name: string; model?: string }
interface AccountStatus {
  loggedIn: boolean;
  expiresAt: number | null;       // epoch ms
  lastRenewedAt: number | null;   // epoch ms
  message: string;
  cars: NioCar[];
  vehicleId: string | null;
  vehicleError: string;
}
interface NioCaptcha { id: string; ticket: string; type?: string }
interface NioCodeResult { ok: boolean; requireCaptcha: boolean; captchaId?: string; message: string }
type NioLoginMode = "sms" | "password";
interface NioNativeLoginInput {
  mode: NioLoginMode; mobile: string; countryCode?: string;
  code?: string; password?: string; captcha?: NioCaptcha;
}
interface AccountBridge {
  onCommand(callback: (command: string, selection?: AccountStatus) => void): () => void;
  onDataUpdated(callback: () => void): () => void;
  status(): Promise<AccountStatus>;
  login(): Promise<AccountStatus>;
  refresh(): Promise<AccountStatus>;
  vehicles(): Promise<AccountStatus>;
  select(id: string): Promise<AccountStatus>;
  logout(): Promise<AccountStatus>;
  sendLoginCode(input: { mobile: string; countryCode?: string; captcha?: NioCaptcha }): Promise<NioCodeResult>;
  nativeLogin(input: NioNativeLoginInput): Promise<AccountStatus>;
}
```

Method mapping (all invoke `nio:account`):

| Method | Action | Payload | Notes |
|---|---|---|---|
| `status` | `status` | none | No lock; no events. |
| `login` | `login` | none | Interactive 1200×825 window; cancel/close → `已取消登录`; lock held. |
| `refresh` | `refresh` | none | Force refresh; success → `onChanged()` → `nio:data-updated`; lock-checked but not held. |
| `vehicles` | `vehicles` | none | Requires login; rediscover; failure sets `vehicleError`; lock held. |
| `select` | `select` | raw vehicle id string | Requires login and id in `cars`; waits `beforeSwitch`; lock held. |
| `logout` | `logout` | none | Waits renewal + `beforeSwitch`; disconnect; clears both stores; lock held. |
| `sendLoginCode` | `send-code` | `{ mobile, countryCode?, captcha? }` | No lock; no events; may include extra `code` field at runtime. |
| `nativeLogin` | `native-login` | `NioNativeLoginInput` | SMS/password; seeds cookie; lock held; calls `onChanged(status)`. |
| `onCommand` | event | — | Subscribes `nio:command`; callback `(command, selection?)`; returns unsubscribe. |
| `onDataUpdated` | event | — | Subscribes `nio:data-updated`; callback no args; returns unsubscribe. |

`nio:command` values:
- Menu: `sync` (设置…), `sidebar` (切换边栏), `refresh` (刷新), `home`, `details`, `trips`, `trends`, `orders`, `checkin`, `tasks` (Cmd+1..7).
- `selection` with second argument `AccountStatus` when profile or vehicleId changed (including native login).
- `showMainWindow(page)` / panel `open(page)` sends the page string; tray login uses `account`.
- Known page ids: `home`, `details`, `trips`, `trends`, `orders`, `checkin`, `tasks`, `sync`, `account`. Unknown values are ignored by the renderer.

### 5.2 `window.nioTray` (tray panel only)

Exposed synchronously by `electron/tray-preload.ts` as `window.nioTray` implementing `TrayBridge` (see §4.6). `close`, `open`, `quit`, `resize` use `send`; `refresh`, `checkin`, `welfare`, `selectCar` use `invoke`; `onRefresh` subscribes `nio:tray:refresh`.

### 5.3 Channels, events, and sender checks

| Direction | Channel | Form | Payload | Notes |
|---|---|---|---|---|
| Renderer → main | `nio:account` | `invoke` | `(action, payload?)` | Main window only. |
| Renderer → main | `nio:tray` | `invoke` or `send` | `(action, payload?)` | Tray panel only; invoke vs send have different error semantics. |
| Main → renderer | `nio:command` | event | `(command: string, selection?: AccountStatus)` | Main window. |
| Main → renderer | `nio:data-updated` | event | none | Main window. |
| Main → renderer | `nio:tray:refresh` | event | none | Tray panel. |

Electron sender checks:
- `nio:account`: `owner = opts.owner()?.webContents`; require `owner` exists, `event.sender === owner`, `event.senderFrame === owner.mainFrame`, and `new URL(owner.getURL()).origin === opts.origin()` (`http://127.0.0.1:<serverPort>`). Else throw `请从看板操作`. The tray panel calling `nio:account` is rejected.
- `nio:tray` invoke: `isFromPanel` (§4.6), else throw `请从状态栏面板操作`.
- `nio:tray` send: `isFromPanel`, else silently ignore.
- Tauri mapping: replace sender/webContents identity with window label + capability + exact origin validation. Main window label may call account commands and listen for `nio:command` / `nio:data-updated`; tray panel label may call tray commands and listen for `nio:tray:refresh`; login WebView label and all third-party frames get no capability. Subframes in the main/panel windows must not be able to invoke (verify `senderFrame` equivalence; Tauri commands do not expose a frame identity by default, so validate the calling window label and restrict remote origin to the top-level page, and test iframe calls explicitly).

### 5.4 Origin strategy (D2)

Default and recommended: **local HTTP same-origin**.
- Main window URL: `http://127.0.0.1:<port>/` (preferred port `17659`; on `EADDRINUSE` fallback to OS-assigned random port). First run adds `?setup=1`.
- Tray panel URL: `http://127.0.0.1:<port>/tray.html`.
- App server binds `127.0.0.1` and rejects requests whose `Host` header is not `127.0.0.1:<localPort>` or whose `Origin` is present and not `http://<Host>` with `403 { ok:false, error:"forbidden" }`.
- Capability must list the **exact** remote origin (no `http://127.0.0.1:*` wildcard) for the main window label and the tray panel label. Because Tauri capabilities are static at build time, a random fallback port breaks a statically configured `remote.urls`. The POC must test this explicitly (O3): either keep 17659 mandatory, add a runtime/dynamic capability mechanism, or record the limitation in the ADR. Do not silently ship a wildcard.
- Custom protocol (`tauri://` or custom scheme) comparison (O5): evaluate relative `fetch`, cookies, CSP, `canvas.getImageData`, Leaflet, dnd-kit, and capability/IPC. Custom protocol changes the origin, so relative `/api` fetches need rewriting/CORS and cookies behave differently. Only choose it if it passes every O1/O5 check and simplifies capability security; otherwise keep local HTTP.
- Login WebView origin is `https://www.nio.cn/` and gets no capability, no shim, no commands.
- `-webkit-app-region` drag regions in `src/desktop.css` (`.title-drag`, `.mac-toolbar`) must be satisfied by initialization-script CSS injection or window configuration (`data-tauri-drag-region`), without editing `src/`.
- CSP: verify the same CSP/security headers as Electron for the local pages; login page CSP is controlled by NIO.

### 5.5 Bridge injection and error handling

- Tauri initialization script runs before any page script and synchronously defines `window.nioAccount` (main window top frame) or `window.nioTray` (tray page top frame). It must not be injected into the login WebView or third-party frames.
- Shim methods return Promises that reject with the exact Chinese message; do not emulate the Electron `Error invoking remote method ...` prefix (renderer `cleanError` strips it if present and otherwise displays the message unchanged).
- `NioAccountPanel.tsx` error cleaning: `message.replace(/^Error invoking remote method .*?: Error: /, "")`; render as text, no HTML parsing.
- Events: `nio:command` shim unwraps payload `{ command, selection? }` into `callback(command, selection)`; `nio:data-updated` and `nio:tray:refresh` call callbacks with no arguments; unsubscribe functions remove the listener.
- `TrayActionResult` normalization and `操作失败` fallbacks are in §4.6.
- Renderer validation fallbacks (for reference): `请输入正确的 11 位手机号`, `请输入短信验证码`, `请输入密码`, `验证码已发送，请查收短信`, `获取验证码失败`, `验证码组件加载失败`, `验证码组件加载失败，请检查网络`, `验证码组件初始化失败，请稍后重试`, `安全验证失败，请重试`.

---

## 6. Frozen error and status strings

### 6.1 Account main process (`electron/nio-account.ts`)

| Trigger | Exact text |
|---|---|
| IPC source check failure | `请从看板操作` |
| Concurrent account operation | `账号操作正在进行` |
| `vehicles`/`select` without login, or `select` id not in cars | `请登录后选择账号下的车辆` |
| Login window canceled/closed | `已取消登录` |
| Login window timeout (interactive 5 min / hidden 30 s) | `官网响应超时，请稍后重试` |
| Login navigation HTTP status >= 400 | `蔚来官网暂时无法访问（HTTP <status>）` |
| Cookie read failure during settle | `读取官网会话失败` |
| Cannot load `https://www.nio.cn/` | `无法打开蔚来官网，请检查网络连接` |
| Vehicle discovery failure (`vehicleError`) | `读取车辆列表失败，请检查网络及账号车辆权限后重试。签到和订单可单独使用。` |
| Legacy session ciphertext (`vehicleError`) | `旧版会话已停用，请重新登录蔚来账号（只会进行一次）` |
| Saved session read/decrypt/parse failure (`vehicleError`) | `读取已保存的会话失败，请重新登录` |
| No cars (`NioSession.setCars` → `vehicleError`) | `账号下未找到可用车辆` |

### 6.2 Session status messages (`scripts/nio-session.ts`)

- `官网账号已切换，请重新登录`
- `官网会话需要重新登录`
- `官网暂未签发新凭据`
- `官网续期暂时失败，稍后自动重试`
- `当前授权被拒绝，请检查账号权限或重新登录`
- `新授权仍被拒绝，请检查账号权限或重新登录`
- `请先登录蔚来账号` (`NioAuthError`)

### 6.3 Login gateway mapping (`scripts/nio-login.ts#loginErrorMessage`)

| `result_code` | Text |
|---|---|
| `frequent_operation` | `操作频繁，请稍后再试` (or server message) |
| `vc_sending_upper_limit_reached` | `短信获取次数已达当日上限` |
| `vc_expired` | `验证码已过期，请重新获取` |
| `vc_validation_failed` | `验证码错误，请重试` |
| `vc_validation_failed_times` | `验证码错误次数过多，请稍后再试` |
| `no_registration` | `该手机号尚未注册，请先注册蔚来账号` |
| `require_captcha` | `需要完成安全验证` |
| `password_error`, `password_incorrect`, `mobile_password_error` | `手机号或密码不正确` |
| other | server `display_msg` / `message`; else `登录失败（<code or 未知错误>）` |

Other fixed messages: `请输入正确的手机号` (`invalid_mobile`), `验证码已发送`, `登录失败`, `登录响应中未找到会话凭据`, `无法获取登录加密公钥`.

### 6.4 Tray/panel

- `请从状态栏面板操作` (invoke source check)
- `车辆参数无效`, `切换车辆失败`, `未知操作`, `请求失败 (<status>)`, `请求失败`, `操作失败`
- `本地服务尚未启动` (port wait timeout, logged not returned over IPC)
- `[tray-panel] 无法加载面板页面`, `[tray-panel] show failed`, `[tray] refresh failed`, `[tray] update failed` (logs)

---

## 7. Identifier, userData, and Electron data directories

### 7.1 Electron identity and paths

- `package.json`: `name: "nio-mate"`, `productName: "NIO Mate"`, `version: "2.0.0"`, `build.appId: "local.niomate.app"`, `build.mac.category: "public.app-category.utilities"`, target `dir`, sign `./scripts/sign-mac.mjs`.
- `app.getPath("userData")`: Electron resolves this from the app name. In packaged builds it is commonly `~/Library/Application Support/nio-mate/` or `~/Library/Application Support/NIO Mate/` depending on Electron/electron-builder name resolution; development and packaged names may differ (`docs/contracts/files.md` §1.1, migration plan §7.4). The POC MUST record the actual directory for both dev and packaged builds; do not assume.
- Files under `<userData>`:
  - `config.env` (global config; created from `resources/config.env.example` / `deploy/.env.example` / default template on first run; placeholder tokens sanitized).
  - `nio-session.enc` (AES-256-GCM JSON v2 envelope of `SavedLogin`; deleted on logout).
  - `session.key` (base64 of 32 random bytes, mode 0600; target contract 0700 dir / 0600 file).
  - `login-device.json` (`{ deviceId, terminal }`; `terminal` is a JSON string).
  - `window-state.json` (`{ x, y, width, height }`; non-atomic write, 500 ms debounce).
  - `data/` (base data dir before profile resolution: `nio-mate.db` + WAL/SHM, profile/vehicle JSON files).
  - `profiles/<profile>/...` (per-profile config, checkin/welfare, per-vehicle data).
  - `Partitions/nio-plus-account/`, `Partitions/nio-plus-alternate/` (Electron persistent session storage for `persist:nio-plus-account` and `persist:nio-plus-alternate`; confirm exact path in evidence). The `mystery-box` partition is non-persistent and ephemeral.
- Legacy migration source: sibling `dirname(userData)/nio-dash-plus`; copies missing entries from `config.env`, `nio-session.enc`, `session.key`, `login-device.json`, `window-state.json`, `data`, `profiles`; skipped if `NIO_SKIP_LEGACY_MIGRATION=1` or target already has `config.env`.
- Environment set in `boot()`: `NIO_APP_MODE=electron`, `NIO_PROJECT_ROOT=app.getAppPath()`, `NIO_USER_DATA=<userData>`, `NIO_DATA_DIR=<userData>/data`, `NIO_ENV_FILE=<userData>/config.env`.

### 7.2 Tauri identity and paths (D5)

- Preferred bundle identifier: `local.niomate.app` (keeps bundle/signing identity; verify it can be retained in Tauri config and stable designated requirement `=designated => identifier "local.niomate.app"`).
- Tauri v2 `app_data_dir()` on macOS is derived from the bundle identifier (expected `~/Library/Application Support/local.niomate.app`); verify empirically for dev and bundled builds and record.
- WKWebView data stores: `WKWebsiteDataStore(forIdentifier:)` stores website data per UUID. Expected roots are under `~/Library/WebKit/<bundle-id>/WebsiteDataStore/<UUID>/` and HTTP storage under `~/Library/HTTPStorages/<bundle-id>/` (verify exact locations; do not rely on them for migration). Electron `Partitions/` and WKWebView stores do not share cookies; upgrading Electron → Tauri may require one re-login unless token injection (R9) succeeds.
- **Status note (2026-12-24, ADR 0012, Proposed; updated in round 3)**: observed unbundled-binary WKWebView store root is `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<uuid>/` (named after the executable, not the identifier). Round 3 added a read-only runtime `identity_paths` probe (`get_status.app.identity_paths`, `ui-commands` 10/10): for the unbundled dev binary the POC resolves `app_data_dir = app_local_data_dir = app_config_dir = ~/Library/Application Support/local.niomate.tauri-poc` (exists=false; nothing created), `app_cache_dir = ~/Library/Caches/local.niomate.tauri-poc` (exists=false), `app_log_dir = ~/Library/Logs/local.niomate.tauri-poc` (exists=false); the WKWebView store root by executable name exists with stores A/B, while `~/Library/WebKit/local.niomate.tauri-poc/WebsiteDataStore` does not exist. Still unmeasured: packaged `.app` `CFBundleIdentifier` / `app_data_dir()` / WKWebView root (expected `~/Library/WebKit/local.niomate.app/WebsiteDataStore/<uuid>/`), final identifier `local.niomate.app`, and Electron `app.getPath("userData")` (candidates `~/Library/Application Support/nio-mate/` or `~/Library/Application Support/NIO Mate/`); no NIO entries in `~/Library/HTTPStorages/`; F7 migration and the dual-write guard are not implemented. D5 remains FAIL.
- Fixed store UUIDs: use the two constants in §2.5 (or any two frozen valid UUIDs recorded in code and evidence). They must never be generated randomly per launch.
- Data directory ownership: `nio-mated` owns `data/`, `config.env`, `nio-session.enc`, `session.key`, `login-device.json`, `window-state.json`; the Tauri shell does not write them directly (except through the migration routine before the core starts).
- Electron → Tauri migration is deferred to Phase 5 but must be specified as a staged transaction (see F7 in §8 and plan §7.4): do not reuse the `config.env exists → return` gate; copy to a temp directory, validate key/ciphertext pair, write a completion marker, atomically rename, enforce 0700/0600, keep dual-write guards and a downgrade test.

---

## 8. Verification matrix

Legend:
- **Automated** = can be decided with synthetic local pages, local harnesses, unit/fixture tests, scripted UI/window introspection, or local server mocks, without a real NIO account.
- **Interactive** = requires the live NIO site/account or human interaction (real login, SMS, captcha, Black-Box server acceptance, cross-day live renewal).
- A row may be both when a synthetic proxy exists but live acceptance is still required.
- Group mapping: `G1–G8` are the Phase 2 verification groups (plan §5 Phase 2 verification items 1–8: G1 cookie/data store, G2 site load/WebKit, G3 auth/Black-Box, G4 persistence/rotation/renewal/transaction/token, G5 sidecar fallback, G6 tray/panel, G7 origin/IPC, G8 deferred parity). `docs/rust-tauri-migration-plan.md` §7.3 has **6 numbered gate items plus a fallback paragraph**, not 8 items: §7.3 item 1 → G1 (plus R1/L7/R6 in G4); item 2 → G2 + G3 (A1–A4); item 3 → G4 (R1–R5, R8); item 4 → G4 (R6/R7/L7) and the hidden-window semantics in G1/G4; item 5 (native gateway/sidecar, seed/token injection) → G3 (A5–A7), G4 (R9) and G5 (S1–S6); item 6 (navigation/third-party/popup/download/permission policy) → G2 (P2/P6) and G7 (O7). G5 also covers the §7.3 fallback paragraph (sidecar packaging/signing/size budget); G6–G8 are plan §5 Phase 2 items 6–8, not §7.3 items. Decisions D1/D2/D4/D5 are separate rows. Current status baseline is `evidence/results.json` / `REPORT.md` §4 (round-4 docs/evidence reconciliation on the round-4 binaries, `generated_at_utc: 2026-12-25T00:28:07Z`; round-3 full rerun evidence retained: PASS 13 / PENDING_USER 15 / FAIL 42 / BLOCKED 0); F1–F8 are FAIL with an explicit DEFERRED disposition (plan §5 Phase 2 item 8 / Phase 5), not PASS; F1 additionally has a Phase 2 degradation decision in `docs/adr/0013-f1-notification-degradation.md` (Proposed, pending approval; plan citations §7.1 line 418 and §11 risk 5).
- Every row records PASS/FAIL, target minimum macOS version, Tauri/wry version, and evidence path under `poc/tauri-poc/evidence/`.

### G1 — Cookie/data store

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| L1 | G1 Cookie/data store | Login WebView uses an isolated non-default `WKWebsiteDataStore`; window 1200×825, hidden for renewal / visible for login, no preload, sandbox/contextIsolation true, nodeIntegration false, backgroundThrottling false. | true | false | Synthetic page in store A sets cookie/localStorage marker; default store and store B unaffected. Window options introspected and match. No preload globals present. |
| L2 | G1 Cookie/data store | Enumerate HttpOnly cookies with all fields: name, value, domain, path, expiresDate, isSecure, isHTTPOnly, sameSite via `WKHTTPCookieStore.getAllCookies` / equivalent (not `document.cookie`). | true | true | Synthetic server sets HttpOnly and JS cookies; enumeration returns both with all 7 fields; JS cannot read HttpOnly; real `nio-account-info` is enumerated and parsed by `parseWebLogin`. |
| L3 | G1 Cookie/data store | Rust `parseWebLogin` matches all 26 frozen vectors in `fixtures/session/vectors.json` plus boundary cases. | true | false | Unit test loads the JSON fixture and asserts exact `{token, expiresAt, userId}` or `null` for all 26; boundary tests for token length, `=`, expiry `0`/negative/`1e11`, numeric strings, cookie expiry min, malformed percent/JWT pass. |
| L4 | G1 Cookie/data store | Record `WKWebsiteDataStore(forIdentifier:)` minimum macOS version (expected macOS 14.0+), Tauri/wry version, and exact API path. | true | false | POC builds and runs on the recorded minimum OS; below minimum it reports a clear error/fallback; evidence records OS version, Tauri/wry version, API symbols. |
| L5 | G1 Cookie/data store | Two fixed store UUIDs (account and alternate), never regenerated per launch. | true | false | Constants frozen in code and evidence (proposed UUIDv5 values in §2.5); repeated launches resolve identical stores; cookie in store A absent from store B and default store. |
| L6 | G1 Cookie/data store | JS cookie vs HttpOnly cookie distinction and capture; removed cookies ignored; `readLogin` name/domain/expiry/unchanged filters exact. | true | false | JS-set cookie readable via `document.cookie`; HttpOnly cookie not readable by JS but enumerated; observer/diff reports added/changed/removed; removed ignored; wrong name, `.nio.com`, `app.nio.cn`, `evil.nio.cn`, expired, and unchanged token/expiry all ignored. |
| L7 | G1 Cookie/data store | Cookie change observation catches async cookie updates after page load (hidden renewal), including set vs removed. | true | true | Synthetic page sets `nio-account-info` 2 s after load; observer/diff fires and hidden renewal finishes before the 8 s settle; removed cookie ignored; real site async renewal observed and recorded. |
| L8 | G1 Cookie/data store | `readLogin` exact domain rule: strip one leading `.`; accept only `nio.cn` and `www.nio.cn`; cookie URL `https://www.nio.cn/`; expiry `<= now` rejected. | true | false | Table-driven synthetic cookie matrix matches §2.4 exactly; `app.nio.cn`, `.nio.com`, `nio.com`, `nio.cn.evil.com`, empty domain rejected; `.nio.cn`, `nio.cn`, `.www.nio.cn`, `www.nio.cn` accepted. |
| L9 | G1 Cookie/data store | End-to-end cookie value round-trip: `encodeURIComponent(JSON)` cookie → enumeration → `parseWebLogin` → token/expiresAt/userId; JWT exp and cookie expiry min preserved. | true | false | Synthetic cookies (encoded, raw JSON without `%`, JWT, expiry variants) produce expected results identical to vectors; seed and site-set cookie formats both handled. |

### G2 — Site load and WebKit compatibility

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| P1 | G2 Site load & WebKit | Real `https://www.nio.cn/` loads and the login component renders in WKWebView. | false | true | Screenshot and network log show page, required scripts/iframes/XHR loaded; login form visible; no fatal JS errors. |
| P2 | G2 Site load & WebKit | Required third-party domains load: `www.nio.cn`, `app.nio.com`, `gateway-front-external.nio.com`, `palm.nio.com`, `cstaticdun.126.net`, plus any observed additional hosts. | false | true | Complete domain inventory recorded; no required resource blocked; top-level navigation guard does not block subresources; allowlist documented for Tauri config/ATS. |
| P3 | G2 Site load & WebKit | WebKit engine vs Chrome UA/fingerprint/UA-CH differences do not cause server rejection. | false | true | UA override string recorded; missing UA-CH documented; login request accepted or explicit PASS/FAIL with server response evidence. |
| P4 | G2 Site load & WebKit | Login component JS/CSP/iframe/storage compatibility in WKWebView. | false | true | No unsupported-API console errors; captcha/iframe/storage flows work; CSP does not block required resources. |
| P5 | G2 Site load & WebKit | TLS/ATS/certificate handling for NIO and third-party hosts. | false | true | All required hosts complete TLS without certificate errors or prompts; ATS configuration recorded. |
| P6 | G2 Site load & WebKit | Top-level navigation guard exact: only `https:` + host `/(^|\.)nio\.(cn|com)$/`; `will-redirect` checked; popups denied. | true | false | Synthetic navigations to allowed hosts succeed; `http://www.nio.cn`, `https://evil.com`, `https://nio.cn.evil.com`, `https://evilnio.com` blocked; redirects to blocked hosts prevented; `window.open` denied. |

### G3 — Auth and Black-Box

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| A1 | G3 Auth & Black-Box | SMS code request and verification login accepted in WKWebView (and/or native gateway). | false | true | Code received; `require_captcha` handled; successful login yields valid `nio-account-info`; error texts match §6.3. |
| A2 | G3 Auth & Black-Box | Password login accepted in WKWebView. | false | true | Successful login yields cookie; wrong password shows mapped error; password never persisted. |
| A3 | G3 Auth & Black-Box | NetEase captcha loads and completes in WKWebView (`cstaticdun.126.net/load.min.js`, default id `7dbe434c7764491daa9aea89c26f4836`, type `netease`). | false | true | Captcha widget renders; `captcha_id`/`ticket` returned; `require_captcha` flow completes; PASS/FAIL recorded. |
| A4 | G3 Auth & Black-Box | Tongdun `fm.js` Black-Box generated in WKWebView (`palm.nio.com`, appName `nio_h5_login` / `community-app-h5`) and accepted by server. | false | true | Black-Box non-empty; login/mystery-box request not rejected for Black-Box; PASS/FAIL and engine-difference notes recorded. |
| A5 | G3 Auth & Black-Box | Native login gateway parity: `requestLoginCode`, `loginWithSms`, `loginWithPassword`, `hashPassword`/pepper, hybrid OAEP, `extractNioLogin`, error mapping, headers, endpoints. | true | true | Mock HTTP tests cover endpoints/headers/body/error codes; password pepper + SHA3-256 + OAEP vectors match Node; live gateway accepts SMS/password; error strings match §6.3. |
| A6 | G3 Auth & Black-Box | `login-device.json` identity shape and reuse. | true | false | First run creates `{deviceId:"<4 alnum>-<23 alnum>", terminal:"{\"name\":\"otherH5\",\"model\":\"other\"}"}`; subsequent runs reuse; `terminal` is a JSON string; write failure non-fatal. |
| A7 | G3 Auth & Black-Box | Native login Black-Box acquisition uses separate ephemeral partition (`mystery-box`), fresh fingerprint per call, empty result tolerated. | true | false | Login partition cookies unchanged; partition not persisted; fresh acquisition per login; `getLoginBlackbox` failure yields `""` and does not abort request. |

### G4 — Persistence, rotation, renewal, transaction, token injection

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| R1 | G4 Persistence & renewal | HttpOnly cookie persists across normal quit and restart in the same data store. | true | true | Set cookie in store, quit, relaunch, enumerate all fields equal; no explicit flush required; real login survives restart. |
| R2 | G4 Persistence & renewal | Persistence across immediate exit (SIGKILL/force quit immediately after cookie set), since WKWebView has no `flushStore`. | true | false | Test exit at 0/100/500/2000 ms after cookie set; record durability window and whether cookie survives; PASS if immediate exit survives or documented required settle/mitigation; no store corruption. |
| R3 | G4 Persistence & renewal | Two-account rotation: partition selection rule; new store cleared before login; old store cleared only after successful commit. | true | true | A(store 0) → B(store 1): store 1 cleared pre-login, B committed, store 0 cleared; B → A(store 0) clears store 1; only current store holds cookies; `SavedLogin.partition` matches. |
| R4 | G4 Persistence & renewal | Failure never destroys the old account: cancel/close, timeout, HTTP >= 400, network error, vehicle discovery failure, concurrent operation. | true | false | Old `nio-session.enc` and old store remain intact; `AccountStatus` still shows old login; new store cleared; exact error strings; discovery failure commits login with `vehicleError`. |
| R5 | G4 Persistence & renewal | Clear single store removes all cookies, localStorage, cache, indexedDB for that store only. | true | false | After clear A, A enumeration/storage/cache empty and durable; store B and default store unchanged. |
| R6 | G4 Persistence & renewal | Hidden renewal: hidden WebView loads `www.nio.cn` in current partition, 30 s deadline, 8 s settle read, cookie observer; distinguishes rotated/extended/unchanged/expired. | true | true | Synthetic rotation → saved + `lastRenewedAt` set; extension → saved; unchanged → `官网暂未签发新凭据`; null/timeout → `官网会话需要重新登录`/`官网响应超时，请稍后重试`; window never visible or focused. |
| R7 | G4 Persistence & renewal | Cross-day silent renewal stability on live site, including sleep/wake. | false | true | >= 24 h run/sleep-wake: renewal succeeds or clean reauth; no visible window flashes; fetch log `蔚来官网已更新会话`; status messages match §6.2. |
| R8 | G4 Persistence & renewal | Account switch transaction: `interacting` lock, `beforeSwitch` waits in-flight work, staged commit after renewal wait; failure rolls back. | true | false | Concurrent login/select/logout/vehicles/native-login rejected `账号操作正在进行`; refresh is lock-checked but does not set it; `beforeSwitch` waits fetch/checkin/welfare/stock-watch/server write; old session active until commit. |
| R9 | G4 Persistence & renewal | Inject `SavedLogin.token` into `WKHTTPCookieStore` to avoid re-login after store loss or Electron → Tauri migration. | true | true | Injected `nio-account-info` has `.nio.cn`, `/`, secure, sameSite lax, expiry `floor(expiresAt/1000)` or now+604800; requests to `www.nio.cn` carry it; site treats as logged in; attributes match `seedSiteCookie`. |
| R10 | G4 Persistence & renewal | Partition legacy/undefined mapping and renewal store selection. | true | false | `prior.partition` undefined renews store 0 and next login uses store 1; partition 0 renews store 0 and next login store 1; partition 1 renews store 1 and next login store 0; mapping persists. |

> **Status note (round 4, 2026-12-24; acceptance criteria unchanged):** R9 stays **PENDING_USER** (real token retrieval/injection not yet exercised by the user). Round 4 added a runtime-verified debug-only retrieval route: `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` holds a visible interactive login window open after `nio-account-info` capture so Web Inspector Storage can be used (gate `show && !hidden && env == "1"`, compiled out of release; hidden renewal/autotest windows unaffected). Evidence: `hold-open-check` debug 6/6, `release-hold-open-check` 3/3, `login-lifecycle-hold-open-env` 10/10, normal `login-capture` 12/12 (auto-close 56.6 ms). Procedure: REPORT §6.8. `login-lifecycle` timings refreshed (rotation inject→capture 89.8 ms, extension 198.8 ms, unchanged settle 8161.9 ms, timeout 1684.4 ms, cancel 593.8 ms).

### G5 — Sidecar fallback (Chromium)

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| S1 | G5 Sidecar fallback | Packaging layout and size budget: Node + `playwright-core` + Chromium `.app`, nested helpers, `externalBin` single-executable limitation. | true | false | Unpacked and compressed sizes, helper list, resource layout recorded; PASS/FAIL against ADR budget; runs from bundled resources without system Node/Chromium. |
| S2 | G5 Sidecar fallback | Sidecar RSS and lifecycle: idle/active RSS, spawn, cancel, hard timeout, parent-exit cleanup, env sanitization, 0600 Unix socket or length-framed stdio, no cookies on disk/argv/env. | true | false | RSS measured vs budget; no orphan processes; env lacks `NIO_WEB_PASSWORD`; protocol tests pass; cookies only over IPC. |
| S3 | G5 Sidecar fallback | Sidecar signing/notarization layout: nested helpers individually signed, hardened runtime, `codesign --verify --deep --strict`, notarization/stapling if publishing. | true | false | `codesign --verify --deep --strict` passes; Gatekeeper/notarization result recorded; stable designated requirement or Developer ID plan documented. |
| S4 | G5 Sidecar fallback | Hidden headed/offscreen/`--headless=new` renewal and Black-Box server acceptance. | true | true | Black-Box non-empty and accepted; hidden renewal succeeds; headless detection documented; PASS/FAIL recorded. |
| S5 | G5 Sidecar fallback | `BrowserLoginProvider` contract: `{mode:"login"|"renew", priorState?, timeoutMs}` → `{ok, login:{token,expiresAt,userId}, state?, errorKind}`; own `parseWebLogin`; no `scripts/` dependency. | true | false | Contract tests for success/cancel/timeout/error; sidecar has its own parser module and no import from `scripts/`; cookies only via IPC. |
| S6 | G5 Sidecar fallback | Fallback trigger and decision: any G1–G4 live gate FAIL → sidecar; if sidecar budget/signing FAIL → Electron helper or alternate. | false | false | ADR records PASS/FAIL inputs and chosen path; no “pure Tauri” decision that sacrifices login reliability; budget/signing evidence attached. |

### G6 — Tray and panel

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| T1 | G6 Tray & panel | Panel window geometry and appearance: 342×470 default, frameless, transparent, `#00000000`, no shadow, no rounded corners, skipTaskbar, non-resizable/movable/min/max/fullscreen, title `NIO Mate`, backgroundThrottling true. | true | false | Window introspection reports exact attributes; screenshot shows transparent corners; default height 470; no white background flash. |
| T2 | G6 Tray & panel | Panel level `pop-up-menu` and visible on all workspaces including full-screen Spaces. | true | false | NSWindow level equals pop-up-menu (`NSPopUpMenuWindowLevel`) or verified equivalent; collection behavior includes `canJoinAllSpaces` + `fullScreenAuxiliary`; panel appears over a full-screen app and on every Space. |
| T3 | G6 Tray & panel | Positioning formulas: horizontal center over tray rect, 8 px work-area clamp, `y = tray.bottom + 6`, `maxHeight = max(240, workArea.bottom - y - 8)`, shrink only if needed; current window size; matching display. | true | false | Test matrix of tray rects/monitors matches exact numbers in §4.3; panel stays within work area except the documented `maxHeight` floor and narrow-work-area cases. |
| T4 | G6 Tray & panel | Toggle and 350 ms debounce; left click toggles panel; visible → hide + `lastHiddenAt`; blur→click < 350 ms no-op; >= 350 ms shows; right click pops native menu; non-darwin opens main window. | true | false | Scripted timings: first click shows; blur then click at 100 ms stays hidden; at 400 ms shows; visible click hides; right click shows menu with 7 items; non-darwin click opens main window. |
| T5 | G6 Tray & panel | Blur hides panel except when DevTools are open. | true | false | Focus loss hides and sets `lastHiddenAt`; with DevTools open, focus loss does not hide; destroyed window guarded. |
| T6 | G6 Tray & panel | Show sequence and port wait: wait up to 60×100 ms; place; show; focus; send `nio:tray:refresh`; load failure destroys, logs, retries next click. | true | false | Port ready at 500 ms still opens; never ready logs `本地服务尚未启动` and does not crash; failed `loadURL` leaves no window and next click retries; refresh event delivered on show. |
| T7 | G6 Tray & panel | `resize` IPC clamp: finite number; ceil; min 220; max `max(240, workArea.bottom - top - 8)`; keep x/width/y; invalid silently ignored; non-panel sender ignored. | true | false | 100→220; 300.2→301; huge→max; NaN/string ignored; non-panel sender ignored; next `place()` uses current height. |
| T8 | G6 Tray & panel | Tray icon template, tooltip, title, 30 s update, update on data/account change. | true | false | `trayTemplate.png` resolved from candidates and template-enabled; tooltip `NIO Mate` then status tooltip; darwin title matches `buildTrayTitle` (default `soc,range`; no data → `蔚来`); immediate + 30 s update; refresh failure still calls update. |
| T9 | G6 Tray & panel | Tray menu exact order, labels, actions, and `fmtPollSec` formatting. | true | false | Items and separators match §4.1; refresh POSTs `/api/fetch-now`; open shows window; quit sets `isQuitting` and exits; poll labels format hours/minutes/seconds correctly. |
| T10 | G6 Tray & panel | Panel routing, actions, and source checks: `/tray.html`, origin guard, window.open denied; invoke actions refresh/checkin/welfare/select; send actions close/open/quit/resize; result normalization; unknown action. | true | false | Each action hits exact endpoint/header; `TrayActionResult` shapes match; panel-only sender; main window rejected `请从状态栏面板操作`; unknown action `未知操作`; `open(page)` hides then sends `nio:command`. |
| T11 | G6 Tray & panel | Panel data refresh: `/api/tray` on load, `nio:tray:refresh`, every 30 s; `resize(scrollHeight+2)` on board/toast; toast 2600 ms. | true | false | Synthetic server counts requests; refresh event reloads; resize calls match content changes; toast auto-hides; `scripts/tray-panel.test.ts` cases pass in ported logic. |
| T12 | G6 Tray & panel | Panel transparency/vibrancy visual parity: alpha corners, no white flash, readable in light/dark, content not clipped. | true | false | Screenshot diff or signed visual check passes; transparency present; no flash on show; layout matches Electron at 342 width. |

### G7 — Origin and IPC

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| O1 | G7 Origin & IPC | Local HTTP same-origin main window: `http://127.0.0.1:<port>/`, relative fetch, cookies, CSP, canvas `getImageData`, Leaflet, dnd-kit. | true | false | Harness verifies relative `/api` fetch, non-tainted canvas, Leaflet tiles/controls, dnd-kit drag; no CORS/CSP errors; results compared with Electron. |
| O2 | G7 Origin & IPC | Capability and sender validation: main window label only, exact remote origin (no wildcard), top-frame/origin checks; panel separate; subframe/login rejected. | true | false | Allowed/denied invoker matrix matches §5.3; errors match; capability lists exact origin; iframe and login WebView calls fail. |
| O3 | G7 Origin & IPC | Port fallback: 17659 busy → random port; main window, panel, account origin follow actual port; capability covers actual origin. | true | false | Dummy listener on 17659 forces fallback; UI loads and IPC works; document whether static capability covers random port and the chosen mitigation/ADR. |
| O4 | G7 Origin & IPC | Login WebView zero business IPC/capability: no shim, no business commands; Tauri/wry injects `window.__TAURI_INTERNALS__` (observed) but all business `invoke` is ACL-rejected; JS probe cannot invoke business commands. | true | false | Probe in login WebView: `window.nioAccount`/`window.nioTray` undefined; `__TAURI__`/invoke denied or absent; main window and panel still work. |
| O5 | G7 Origin & IPC | Custom protocol comparison (D2): relative fetch/CORS/cookies/CSP/canvas/Leaflet/dnd-kit/capability. | true | false | PASS/FAIL matrix recorded; local HTTP remains default unless custom protocol passes all; rationale in ADR. |
| O6 | G7 Origin & IPC | Synchronous shim injection before first script; React zero diff; desktop class; TrayPanel loads. | true | false | `git diff <baseline> -- src/ apps/web/` empty; `window.nioAccount` exists before module evaluation; `Desktop` loads and `desktop` class added; tray page gets `nioTray`; login gets neither. |
| O7 | G7 Origin & IPC | Navigation guards for main window and panel; window.open denied; external http/https opened via shell/opener; downloads/permissions policy. | true | false | Non-origin navigations blocked in both windows; external http/https opens system browser; non-http blocked; panel allows only same origin; login downloads/permissions denied. |
| O8 | G7 Origin & IPC | Bridge method/event/error parity: all `nioAccount`/`nioTray` methods, events `nio:command`/`nio:data-updated`/`nio:tray:refresh`, unsubscribe, error texts, status shape, lock semantics. | true | false | Contract test enumerates shapes and return/rejection texts; `cleanError` works with/without prefix; selection payload correct; unknown command ignored; concurrent action returns `账号操作正在进行`. |

> **Status note (round 4, 2026-12-24; acceptance criteria unchanged):** O3 is **PASS** with the busy-port trigger actually executed: a dummy TCP listener held `127.0.0.1:17659` (PID 50051) while `origin-http` ran with `POC_FORCE_PORT_FALLBACK` unset; the server bound random port **63737** (`used_preferred=false`, `forced_fallback_env=null`) and all 9/9 checks passed (exit 0). The preferred-port run (17659, `used_preferred=true`, 9/9) and the env-forced fallback run (62604, `used_preferred=false`, 9/9) are retained from round 3. Evidence: `evidence/logs/origin-http-busy-fallback.stdout.json`, `evidence/verification/logs/origin-http-busy-fallback.json, origin-http-busy-fallback-listener.log`, `exit-origin-http-busy-fallback.txt`, `origin-http.stdout.json`, `origin-http-forced-fallback.stdout.json`. O2 / D2 remain FAIL (wildcard capability; exact origin not implemented).

### G8 — Deferred desktop parity

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| F1 | G8 Deferred parity | Notification click callbacks: hidden-to-tray info (no click callback), stock alert (open URL then main window), vehicle alert (main window); `Notification.isSupported()` guard. | true | false | Click handlers fire; URLs opened only http/https; hidden info has no click handler; unsupported platform skips; if native click callback is unavailable, ADR documents degradation. |
| F2 | G8 Deferred parity | Window state persistence and multi-display clamp: default 1180×790, min 960×640, 80×40 overlap rule, 500 ms debounce, save on close/before-quit, invalid parse → null. | true | false | All `src/lib/window-state.test.ts` cases pass in ported logic; `window-state.json` shape; off-screen recovery; minimized/destroyed skipped. |
| F3 | G8 Deferred parity | Application menu and shortcuts: settings `CmdOrCtrl+,` → `sync`; sidebar `CmdOrCtrl+Alt+S`; refresh `CmdOrCtrl+R`; `CmdOrCtrl+1..7` pages; zoom/fullscreen roles; file/edit/window menus. | true | false | Each accelerator emits exact `nio:command`; labels match §9/contract §6.1; menu installed only on macOS. |
| F4 | G8 Deferred parity | Autostart/login item checkbox: initial checked state from `openAtLogin`; toggle persists; label `登录时打开`. | true | false | State reflects OS login items; toggling persists across relaunch; checkbox label/state match. |
| F5 | G8 Deferred parity | Single instance, Dock activate, close-to-tray, first-hide notification once, quit cleanup. | true | false | Second launch exits and first shows; close hides not quits; first-hide notification once; `before-quit` cleans tray/panel/account/server; `window-all-closed` no-op. |
| F6 | G8 Deferred parity | External links policy: main window `window.open` → `shell.openExternal` then deny; opener only http/https; login/panel `window.open` denied. | true | false | http/https open externally; `file:`, `javascript:`, `data:` rejected; no in-app popup; panel/login deny all. |
| F7 | G8 Deferred parity | Electron userData → Tauri data directory staged one-time migration (D5/§7.4): sources `nio-mate`, `NIO Mate`, `nio-dash-plus`; copy config/session/key/device/window-state/data/profiles/SQLite; validate key+ciphertext; 0700/0600; completion marker; interrupt retry; dual-write guard; downgrade test. | true | false | Migration rehearsal passes; interrupted migration retries; key+ciphertext validated; no data loss; upgrade → Tauri → Electron → Tauri rollback test passes. |
| F8 | G8 Deferred parity | Remove Electron GPU workaround; WebKit rendering parity for maps, charts, canvas, transparency, drag regions; document renderer crash recovery. | true | false | No GPU crashes; visual smoke passes; drag regions work without editing `src/desktop.css`; crash/relaunch policy recorded. |

### Decisions

| ID | Group | Requirement | Automated | Interactive | Acceptance criteria |
|---|---|---|---|---|---|
| D1 | D1 Login architecture | Decide WKWebView vs Chromium sidecar from Phase 2 evidence. | false | true | ADR records PASS/FAIL for G1–G4 and S1–S4; any login/renewal/Black-Box FAIL → sidecar; if sidecar budget/signing fails → Electron helper or alternate; no pure-Tauri sacrifice. |
| D2 | D2 Frontend origin | Decide local HTTP same-origin vs custom protocol. | true | false | ADR compares O1/O3/O5; local HTTP default; capability and port-fallback strategy documented; exact remote origin (no wildcard). |
| D4 | D4 Platform & release | Platform scope and release/signing approach: macOS only; productName `NIO Mate`; category utilities; ad-hoc stable designated requirement or Developer ID + notarization; auto-update deferred. | true | false | Signed build verifies (`codesign --verify --deep --strict`); decision and notarization status recorded; platform scope documented. |
| D5 | D5 Identifier & userData | Verify identifier `local.niomate.app` and actual Tauri userData path; fixed store UUIDs; migration plan; no dual write. | true | false | Bundle identifier verified in signed app; dev and packaged userData paths recorded; F7 migration rehearsal passes; Electron/Tauri write guard documented. |

---

## 9. Main window and deferred parity reference (Phase 5)

These are not required to be fully built for the Phase 2 decision gates, but the spec is frozen so Phase 5 does not re-derive it.

### 9.1 Main window (`electron/main.ts`)

- Default `1180 x 790`, min `960 x 640`; `show: false`, `ready-to-show` → `show()`.
- macOS: `titleBarStyle: "hiddenInset"`, `trafficLightPosition: { x: 18, y: 19 }`, `vibrancy: "sidebar"`, `visualEffectState: "followWindow"`, `backgroundColor: "#00000000"`. Non-darwin: none of these.
- `title: "NIO Mate"`; webPreferences `contextIsolation: true`, `nodeIntegration: false`, `sandbox: true`, `preload: preload.cjs`, `backgroundThrottling: true`.
- URL `http://127.0.0.1:<port>/`, `?setup=1` when `config.env` was newly created (Desktop sets initial page `account`).
- `will-navigate`: prevent if target origin !== local origin.
- `setWindowOpenHandler`: `shell.openExternal(target)` then `{ action: "deny" }`.
- `console-message` log `[renderer:<level>] ...`; `did-fail-load` log; `render-process-gone` logs and recreates window after `400 ms` if not quitting and port exists.
- DevTools only if `!app.isPackaged && NIO_DEVTOOLS === "1"`.
- `resize` / `move` → 500 ms debounced `saveWindowState` (`getNormalBounds()`, skip destroyed/minimized/zero size); `close` saves immediately; `close` when not quitting prevents default, hides, and calls `notifyHiddenToTray()` once per process (title `NIO Mate`, body `窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。`, no click handler); `closed` nulls `mainWindow`.
- `window-all-closed` is a no-op; `activate` → `showMainWindow()`.
- Single instance: `app.requestSingleInstanceLock()`; if not obtained `app.quit()`; `second-instance` → `showMainWindow()`.
- `before-quit`: `isQuitting = true`, clear/save window state, destroy tray and panel controllers, `account.stop()`, close server.
- GPU workaround: unless `NIO_DISABLE_GPU === "0"`, `app.disableHardwareAcceleration()` and append `disable-gpu`, `disable-gpu-compositing`, `disable-accelerated-2d-canvas`, `disable-accelerated-video-decode` (Electron 35 + macOS 26 GPU crash workaround; remove for WKWebView and retest).

### 9.2 Window state (`src/lib/window-state.ts`)

- File `<userData>/window-state.json`, `{ x, y, width, height }` integers.
- `parseWindowBounds(raw)`: object; x/y/width/height finite numbers; width/height > 0; all `Math.round`; else `null`.
- `clampWindowBounds(saved, workAreas)`:
  1. Filter valid work areas (finite x/y/width/height, positive width/height).
  2. `width = max(960, round(saved?.width ?? 1180))`, `height = max(640, round(saved?.height ?? 790))`.
  3. If no valid areas: saved → `{ x, y, width, height }`; else `{ width, height }`.
  4. For each area compute intersection of saved (with clamped width/height); a screen matches only if overlap width >= 80 and height >= 40; pick largest overlap area (first in list wins ties).
  5. No saved or no match: primary `areas[0]`; return `{ width: min(width, floor(area.width)), height: min(height, floor(area.height)) }` without x/y (centered by OS).
  6. Match: `fitWidth = min(width, floor(area.width))`, `fitHeight = min(height, floor(area.height))`; `x = clamp(round(saved.x), area.x, area.x + area.width - fitWidth)`, `y = clamp(round(saved.y), area.y, area.y + area.height - fitHeight)`; `clamp` returns min when max < min.
- Frozen test examples in `docs/contracts/desktop-ipc.md` §4.5 (primary `{0,25,1440,875}`, secondary `{1440,0,1920,1080}`; `{400,500,1180,790}` → `{x:260,y:110}`; etc.) must all pass.

### 9.3 Menu and shortcuts (`installMenu`, macOS only)

| Menu | Item | Accelerator | Action |
|---|---|---|---|
| app.name | 设置… | `CmdOrCtrl+,` | `send("sync")` |
| app.name | 登录时打开 (checkbox) | — | initial `app.getLoginItemSettings().openAtLogin`; click `app.setLoginItemSettings({ openAtLogin: item.checked })` |
| app.name | about / services / hide / hideOthers / unhide / quit | standard roles | quit goes through `before-quit` |
| 文件 / 编辑 | `fileMenu`, `editMenu` | standard roles | — |
| 显示 | 切换边栏 | `CmdOrCtrl+Alt+S` | `send("sidebar")` |
| 显示 | 刷新 | `CmdOrCtrl+R` | `send("refresh")` |
| 显示 | 车辆概览 / 车辆详情 / 行程地图 / 历史趋势 / 服务订单 / 积分签到 / 自动任务 | `CmdOrCtrl+1..7` | `send("home" / "details" / "trips" / "trends" / "orders" / "checkin" / "tasks")` |
| 显示 | resetZoom / zoomIn / zoomOut / togglefullscreen | standard roles | — |
| 窗口 | `windowMenu` | standard role | — |

`send(command)` calls `showMainWindow()` then `mainWindow?.webContents.send("nio:command", command)`. `sync` and `account` are valid command values but not in Cmd+1..7.

### 9.4 Notifications and alerts (`electron/main.ts`, contract §6.3)

- All notifications check `Notification.isSupported()` first.
- Hidden-to-tray: title `NIO Mate`, body `窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。`; no click handler; once per process.
- Stock alert: title `item.name + (item.status === "in_stock" ? " 有货" : " 库存更新")`; body `item.label` for non-`in_stock`, otherwise `item.goodsName ? item.goodsName + " 现在有货了" : "监控的商品现在有货了"`; click opens `item.url` if present via `shell.openExternal`, then `showMainWindow()`.
- Vehicle alert: title `alert.title`, body `alert.body`; click `showMainWindow()`.
- Alert rules: default low SOC 20, tyre 2.2–3.4 bar, tyre temp 75 °C, cooldown 6 h; env overrides `NIO_ALERT_LOW_SOC` (`0` disables; negative/non-numeric → 20), `NIO_ALERT_COOLDOWN_MIN` (finite > 0 minutes); keys `low_battery`, `unlocked`, `charge_complete`, `tyre`; state in `<dataDir>/vehicle-alerts.json`.
- Webhook: only when `NIO_NOTIFY_WEBHOOK` non-empty; POST JSON, 8 s timeout, `redirect: "error"`, failures non-fatal; payloads for Feishu / WeCom / DingTalk / generic as in contract §6.3.

### 9.5 Data directory migration (Phase 5, plan §7.4)

- Do not reuse Electron's `config.env exists → return` gate. Use a staged transaction before any core process creates files or opens SQLite:
  1. Confirm source app is closed (cross-app lock / refuse start).
  2. Copy to a temporary directory; SQLite via online backup API or copy `data/` including WAL/SHM at a quiet point.
  3. Validate (key must accompany ciphertext and be verified first).
  4. Write completion marker (e.g. `.migration-v1.done`).
  5. Atomic rename; clean temp on failure and retry.
- Migration items: `config.env`, `nio-session.enc`, `session.key`, `login-device.json`, `window-state.json`, `data/`, `profiles/`, SQLite; `NIO_SKIP_LEGACY_MIGRATION=1` skip; preserve `0700`/`0600`.
- Dual-write and rollback: Electron and Tauri are different apps, so single-instance locks cannot prevent sequential runs. Write state/version markers in both directories; on startup, if the other app's newer marker is present, refuse to write or prompt; define downgrade path (export/copy back or warn) and test upgrade → Tauri writes → rollback Electron → re-upgrade Tauri.

---

## 10. POC evidence requirements

Each matrix row must record in `poc/tauri-poc/evidence/`:
- Row ID, date, macOS version, hardware architecture, Tauri/wry version, WebKit version.
- PASS / FAIL / BLOCKED and whether the result came from synthetic harness or live account.
- For login rows: exact `WKWebsiteDataStore` UUIDs, observed cookie attributes (redact values), observed persistence timing, domain inventory, UA string, Black-Box acceptance result.
- For tray rows: tray rect, monitor work area, computed x/y/height, observed window level and collection behavior, focus/blur timestamps, resize sequence.
- For origin rows: actual port (including fallback), capability file excerpt, allowed/denied invoker matrix, custom-protocol comparison results.
- For sidecar rows: package layout, sizes, RSS samples, signing/notarization output.
- For decisions: ADR link and rationale for D1, D2, D4, D5.
