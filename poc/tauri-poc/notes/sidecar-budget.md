# Chromium Sidecar Budget — NIO Mate Phase 2 POC (D1 fallback gate)

> Measured: 2026-12-24 on macOS 27.0 (build 26A428), arm64 (Apple M2, 8 CPU, 16 GiB RAM), Node v22.24.0, npm 10.9.9.
> Scope: whether a bundled Chromium sidecar (`Node + playwright-core + Chromium`) is feasible for macOS as the D1 fallback when the WKWebView login gate fails (see `docs/rust-tauri-migration-plan.md` §7.3 item 5 and §7.5, and `poc/tauri-poc/notes/desktop-spec.md` G5/S1–S6).
> Evidence: `poc/tauri-poc/evidence/sidecar-budget.json` (first run); isolated re-run `poc/tauri-poc/evidence/verification/sidecar-budget-rerun.json` (payload/zip/signing identical; RSS within ~1%: offscreen-headed idle 903.87 MB / loaded 959.3 MB; headless-shell idle 390.07 MB / loaded 436.32 MB; page ready 73.8–171.3 ms; plain-Node Tongdun probe 2296 ms — see §1). Registry note (2026-12-24): the sidecar evidence is pre-remediation and `sidecar/` was not changed in round 3 or round 4; matrix S2/S4 cite the rerun values. The raw JSON `acceptance` / `budget.overall.realNioAcceptance` fields recorded by the measurement script as `PENDING_USER` were annotated to **FAIL (S4)** (`acceptance_annotation`, 2026-12-24T22:18:41Z; original script values preserved; raw measurements unchanged) so raw evidence matches the matrix. Scripts: `poc/tauri-poc/sidecar/`. Scratch data: `/tmp/poc-sidecar/`.
> No Developer ID certificate is installed on this machine; **notarization was not tested**.

## Verification legend

- **[M]** measured on this machine (file sizes, `ps -o rss=`, `footprint -p`, `codesign`, launch tests, imports).
- **[C]** code/static inspection (imports, hardcoded paths, Electron dependencies).
- **[P]** pending user / live service (`PENDING_USER`).
- **[X]** not tested / unknown.

Units: **MB = 1,000,000 bytes** (decimal), **MiB = 1,048,576 bytes**. RSS is read with `ps -o rss= -p <pid>` (KiB); RSS MB = KiB × 1024 / 1,000,000. Payload sizes use logical file bytes (`st_size`); `du` allocated sizes are noted where relevant. Thresholds are evaluated in decimal MB, with MiB status recorded alongside where unit sensitivity matters.

## 0. TL;DR verdict

| Gate item | Proposed threshold | Measured | Status |
|---|---|---:|---|
| Uncompressed payload — default `install chromium` (official Node + `playwright-core` + Chromium + headless shell + ffmpeg) | ≤ 600 MB | **684.11 MB** (652.41 MiB) | **FAIL** |
| Uncompressed payload — trimmed Chromium-only (official Node + `playwright-core` + Chromium + ffmpeg; no headless shell) | ≤ 600 MB | **484.49 MB** (462.05 MiB) | **PASS** |
| Compressed zip — full default payload | ≤ 250 MB | **297.19 MB** (283.43 MiB) | **FAIL** |
| Compressed zip — trimmed Chromium-only payload | ≤ 250 MB | **206.63 MB** (197.06 MiB) | **PASS** |
| Idle RSS — full Chromium sidecar total (`ps -o rss=` sum, Node + browser tree, offscreen headed) | ≤ 300 MB | **900.87 MB** (browser 767.49 + Node 133.38) | **FAIL** |
| Idle RSS — headless-shell sidecar total (Playwright default headless) | ≤ 300 MB | **389.55 MB** (browser 256.39 + Node 133.38) | **FAIL** |
| Loaded RSS — full Chromium sidecar total | ≤ 450 MB | **958.86–974.50 MB** | **FAIL** |
| Launch time (`chromium.launch()` resolve) | ≤ 5,000 ms | 257–826 ms warm; 2,046 ms cold resigned copy | **PASS** |
| Page ready (`goto` → JS/canvas result) | ≤ 2,000 ms | 83–165 ms | **PASS** |
| Ad-hoc nested-first `codesign` + `codesign --verify --deep --strict` | must pass | 13 nested items signed; verify rc 0 | **PASS** |
| Ad-hoc + hardened runtime (`--options runtime`) launch | must launch | verify rc 0, **launch fails** (library validation Team ID) | **FAIL** |
| Notarization / Gatekeeper acceptance for distribution | required to publish | not tested (no Developer ID); `spctl` rejects ad-hoc | **UNKNOWN** |
| Plain Node reuse of `scripts/nio-login.ts` / `scripts/mystery-box-blackbox.ts` via tsx | must import | both import and run; checks pass | **PASS** |
| Plain Node reuse via native Node 22.24 type-stripping | — | both fail (`ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX`, `ERR_MODULE_NOT_FOUND`) | **FAIL** |
| Plain Node reuse of `electron/nio-account.ts` | — | static `electron` import; cannot import | **FAIL** |
| Real NIO login / renewal / Tongdun Black-Box server acceptance | live gate | not executable with this POC (no `BrowserLoginProvider`, S5 FAIL); matrix **S4 = FAIL** | **FAIL (not tested; blocked on S5 + budget/notarization)** |

**Overall budget gate: FAIL as written.** The size budgets pass only if the 199.61 MB headless shell is omitted and full Chrome is forced via `executablePath`; the default Playwright install fails both size budgets. The 300 MB idle RSS budget fails under the requested `ps -o rss=` sum for every full-Chromium mode (≈901–916 MB sidecar total) and for the headless-shell sidecar total (≈390 MB). Summed physical footprint is much lower (305–321 MiB idle with a blank page; ≈212 MiB before page creation; 329–342 MiB loaded), but still slightly over 300 MiB once a page exists. Real NIO acceptance is **FAIL (not tested; blocked on S5 + budget/notarization)** — matrix S4 = FAIL, not a user-executable PENDING_USER item (no `BrowserLoginProvider`). The table above reports the first run; the isolated re-run (`evidence/verification/sidecar-budget-rerun.json`) recorded the same payload/zip/signing results and RSS within ~1% (offscreen-headed idle 903.87 MB / loaded 959.3 MB vs 900.87 / 958.86 MB here), with identical FAIL/PASS statuses.

---

## 1. Method and reproduction

Everything is reproducible from `poc/tauri-poc/sidecar/measure.sh`:

```bash
/Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/measure.sh
```

With caches present the run took ≈76 s; a fresh run additionally downloads Chrome for Testing (169.2 MiB), the headless shell (92.4 MiB), ffmpeg (1 MiB), and the official Node tarball (47.72 MiB). Env overrides: `NIO_MATE_ROOT`, `POC_SIDECAR_WORK` (default `/tmp/poc-sidecar`), `POC_SIDECAR_EVIDENCE`, `FORCE_NPM_INSTALL=1`, `FORCE_BROWSER_INSTALL=1`, `FORCE_ZIP=1`.

| Script | Purpose |
|---|---|
| `sidecar/measure.sh` | Orchestrates install, Chromium download, official Node fetch, resign experiments, launch/RSS tests, plain-Node checks, zips, and evidence collection. |
| `sidecar/launch-test.mjs` | Serves `test-page.html` on `127.0.0.1`, launches Chromium via `playwright-core`, verifies JS + 2D canvas (+ WebGL), measures launch timing and RSS (`ps -o rss=`) plus physical footprint (`footprint -p`) at after-launch / idle / loaded, and checks for orphan processes after close. |
| `sidecar/test-page.html` | Local test page: JS arithmetic (`1²+2²+3²+4²=30`), 256×256 2D canvas gradient + green rectangle + text, pixel readback, SHA-256 of PNG data URL, WebGL probe. |
| `sidecar/resign.sh` | Copies a Chromium `.app` with `ditto`, signs nested code inside-out, verifies, runs `spctl`, and logs every command. Modes: `adhoc`, `stable`, `runtime`. |
| `sidecar/check-plain-node.mjs` | Runs under `tsx`; imports `scripts/nio-login.ts` and `scripts/mystery-box-blackbox.ts` in plain Node, exercises pure functions and the Playwright Black-Box path on a local page, scans import graphs for `electron`, and tests native Node imports and `electron/nio-account.ts`. |
| `sidecar/collect.py` | Computes sizes, parses logs, and writes `evidence/sidecar-budget.json`. |

Raw artifacts: `/tmp/poc-sidecar/logs/` (`playwright-install.log`, `launch-*.json`, `launch-*.log`, `resign-*.log`, `plain-node.json`, `measure.log`, `collect.log`); zips in `/tmp/poc-sidecar/work/`; resigned copies in `/tmp/poc-sidecar/work/resign-{adhoc,stable,runtime}/`.

A second isolated run (`POC_SIDECAR_WORK=/tmp/poc-sidecar/verify`) completed with exit 0 and reproduced identical payload/zip sizes, bundle sizes, codesign results, and per-mode pass/fail statuses (RSS varied by roughly 1% between runs); the verify scratch directory was removed after comparison. Its recorded evidence is `evidence/verification/sidecar-budget-rerun.json` (`POC_SIDECAR_EVIDENCE`): uncompressed full default 684.11 MB / chromium-only 484.49 MB; zip 297.19 / 206.63 MB; ad-hoc signing 13 nested items verify rc 0 / spctl rc 3; hardened-runtime ad-hoc launch FAIL; notarization untested (UNKNOWN); offscreen-headed RSS 903.87 MB idle / 959.3 MB loaded. The Playwright CDN was reachable from this machine; the download succeeded without a proxy. Exact install command:

```bash
cd /tmp/poc-sidecar/scratch
PLAYWRIGHT_BROWSERS_PATH=/tmp/poc-sidecar/browsers \
  node node_modules/playwright-core/cli.js install chromium
```

---

## 2. Node runtime sizes **[M]**

The current machine's `node` (`/opt/homebrew/bin/node` → `/opt/homebrew/Cellar/node@22/22.24.0/bin/node`) is a **Homebrew dynamic build**: the 67 KB executable links `@rpath/libnode.127.dylib` and 14 Homebrew dylibs. It is not a self-contained binary.

| Component | Bytes | MB | MiB |
|---|---:|---:|---:|
| Current Node executable | 67,024 | 0.07 | 0.06 |
| `libnode.127.dylib` | 41,668,560 | 41.67 | 39.74 |
| 14 Homebrew dylibs (openssl, icu4c, sqlite, zstd, brotli, c-ares, simdjson, libuv, nghttp2, nghttp3, uvwasi) | 14,680,864 | 14.68 | 14.00 |
| **Current Node closure (16 files)** | **56,416,448** | **56.42** | **53.80** |
| Homebrew `Cellar/node@22/22.24.0` directory (includes npm/corepack/headers) | 54,604,502 (58,700 KiB du) | 54.60 | 52.07 |
| **Official Node v22.24.0 darwin-arm64 `bin/node`** | **113,129,696** | **113.13** | **107.89** |
| Official Node tarball (`node-v22.24.0-darwin-arm64.tar.gz`) | 50,034,294 | 50.03 | 47.72 |
| Official Node extracted directory (includes npm/corepack) | 184,620,709 | 184.62 | 176.07 |

- Official tarball SHA-256 matches `3c50870c74752340f1413be9b5005f1b1d71dbbe8e1a890a9425568614a75b5b`; the binary links only `/usr/lib` and `/System/Library` (self-contained). **[M]**
- **Bundling implication:** the Homebrew closure is smaller (56.42 MB) but has `/opt/homebrew/...` install names and `@rpath` references; it cannot be copied as-is into a Tauri resource directory without relocation (`install_name_tool`) or bundling all 15 dylibs at matching paths. The realistic payload uses the official static Node binary (113.13 MB). **[C]**

---

## 3. `playwright-core` 1.60.0 package **[M]**

| Metric | Value |
|---|---:|
| Version | 1.60.0 |
| Logical size | 12,469,960 bytes = **12.47 MB** / **11.89 MiB** |
| Files | 106 |
| Browser manifest | `chromium` revision 1223, Chrome for Testing 148.0.7778.96; `chromium-headless-shell` revision 1223; `ffmpeg` revision 1011 |

Installed with `npm install --no-fund --no-audit --ignore-scripts` in `/tmp/poc-sidecar/scratch` (same pin as `apps/session/package.json`: `"playwright-core": "1.60.0"`). `tsx@4.19.4` was installed in the same scratch directory only for the plain-Node checks; it is **not** included in the payload totals below (a production sidecar would pre-bundle TS with esbuild, as `apps/session/Dockerfile` does).

---

## 4. Playwright Chromium download **[M]**

`cli.js install chromium` succeeded and downloaded three components. Default install pulls **both** full Chrome for Testing and the headless shell; `--only-shell` and `--no-shell` flags exist if trimming is desired.

| Component | Archive size (from install log) | Extracted bytes | MB | MiB | Files |
|---|---:|---:|---:|---:|---:|
| Chrome for Testing 148.0.7778.96 (Playwright chromium v1223) | 169.2 MiB | 356,284,738 | 356.28 | 339.78 | 334 |
| Chrome Headless Shell 148.0.7778.96 (v1223) | 92.4 MiB | 199,614,542 | 199.61 | 190.37 | 19 |
| FFmpeg (Playwright ffmpeg v1011) | 1.0 MiB | 2,606,838 | 2.61 | 2.49 | 4 |
| **All browsers (`/tmp/poc-sidecar/browsers`)** | **262.6 MiB archives** | **558,506,179** | **558.51** | **532.63** | **358** |

- `du -sk /tmp/poc-sidecar/browsers` = 546,512 KiB (533.7 MiB allocated).
- Upstream download archives + official Node tarball = **310.32 MiB / 325.39 MB**, already over the 250 MB compressed budget for the full default set.
- The extracted Chrome for Testing app alone is 356.27 MB / 339.77 MiB (326 files; `du -sk` 348,956 KiB). **[M]**

---

## 5. Uncompressed and compressed payload totals **[M]**

### 5.1 Uncompressed variants

| Payload variant | Bytes | MB | MiB | Status vs 600 MB |
|---|---:|---:|---:|---|
| **Full default** — official Node + `playwright-core` + Chromium + headless shell + ffmpeg | 684,105,774 | **684.11** | 652.41 | **FAIL** (also FAIL in MiB) |
| **Trimmed Chromium-only** — official Node + `playwright-core` + Chromium + ffmpeg | 484,491,232 | **484.49** | 462.05 | **PASS** |
| Headless-shell-only — official Node + `playwright-core` + headless shell + ffmpeg | 327,821,036 | 327.82 | 312.63 | PASS (but cannot show visible login window) |
| Browsers + `playwright-core` only, full default (no Node) | 570,976,078 | 570.98 | 544.53 | PASS (reference) |
| Browsers + `playwright-core` only, Chromium-only (no Node) | 371,361,536 | 371.36 | 354.16 | PASS (reference) |
| Full default with Homebrew dynamic Node closure | 627,392,526 | 627.39 | 598.33 | **FAIL** in MB / PASS in MiB (unit-sensitive) |
| Chromium-only with Homebrew dynamic Node closure | 427,777,984 | 427.78 | 407.96 | PASS |

The `playwright-core` package plus Chromium and ffmpeg is 371.36 MB (354.16 MiB); adding the official Node binary brings the trimmed payload to 484.49 MB. The headless shell adds 199.61 MB and pushes the default payload to 684.11 MB.

### 5.2 Compressed (zip) variants

Built with `ditto -c -k --sequesterRsrc --keepParent` over a staging directory containing `node`, `playwright-core/`, and `browsers/`:

| Zip | Bytes | MB | MiB | Status vs 250 MB |
|---|---:|---:|---:|---|
| Full default payload (`/tmp/poc-sidecar/work/sidecar-full.zip`) | 297,194,918 | **297.19** | 283.43 | **FAIL** (also FAIL in MiB) |
| Trimmed Chromium-only payload (`/tmp/poc-sidecar/work/sidecar-min.zip`) | 206,627,812 | **206.63** | 197.06 | **PASS** |
| Upstream archives (Chrome for Testing + headless shell + ffmpeg + Node tarball) | — | 325.39 | 310.32 | FAIL |

**Size conclusion:** both size budgets are **CONDITIONAL**: they pass with the trimmed Chromium-only payload (484.49 MB uncompressed / 206.63 MB compressed) and fail with Playwright's default `install chromium` set (684.11 MB / 297.19 MB). Trimming requires omitting `chromium-headless-shell` and always supplying `executablePath` to the bundled full Chrome (see §6).

---

## 6. Launch, JS/canvas verification, timing, and RSS **[M]**

Test page served on `127.0.0.1` (ephemeral port). Every successful mode passed:

- JS check: `[1,2,3,4].map(x=>x*x).reduce(...) === 30`
- 2D canvas check: 256×256 gradient + green rectangle + text; green pixel at (40,40) = `[0,255,0,255]`; corner pixel at (250,250) = `[5,0,249,255]`; PNG data URL SHA-256 present (64 hex chars)
- WebGL probe: context created in all successful modes (renderer varies, see below)
- Orphan processes after `browser.close()`: **0** in every mode

RSS is the sum of `ps -o rss= -p <pid>` across the descendant process tree of the Node test process (excluding the transient `ps` itself). "Sidecar total" adds the Node process RSS. Physical footprint is the sum of `footprint -p <pid> -f bytes --noCategories` for the same processes.

| Mode | Executable used | Launch ms | Page ready ms | Idle browser RSS MB | Idle sidecar RSS MB | Idle footprint MiB | Loaded sidecar RSS MB | Loaded footprint MiB | Processes (idle) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `headless-default` (no `executablePath`) | `chrome-headless-shell` | 364.8 | 82.9 | 256.39 | 389.55 | 155.5 | 436.03 | 170.8 | 4 |
| `headless-full` (`headless:true`, `executablePath`, `--sandbox`) | Google Chrome for Testing | 826.0 | 164.5 | 780.55 | 913.70 | 321.2 | 962.97 | 341.7 | 6 |
| `headless-new` (`headless:false` + `--headless=new`, `--sandbox`) | Google Chrome for Testing | 275.5 | 122.3 | 776.00 | 909.79 | 312.5 | 960.05 | 341.3 | 6 |
| `offscreen-headed` (`headless:false`, `--window-position=-3000,-3000 --disable-gpu`, `--sandbox`) | Google Chrome for Testing | 261.2 | 117.4 | 767.49 | 900.87 | 305.2 | 958.86 | 329.4 | 6 |
| `offscreen-headed-gpu` (same, GPU enabled, `--sandbox`) | Google Chrome for Testing | 257.1 | 127.8 | 783.14 | 916.47 | 307.5 | 974.50 | 341.5 | 6 |
| `resigned-headless-full` (ad-hoc re-signed copy, `--sandbox`) | Google Chrome for Testing (resigned) | 2,046.5 | 141.2 | 781.27 | 914.59 | 314.3 | 966.89 | 342.1 | 6 |
| `resigned-offscreen-headed` (ad-hoc re-signed copy, `--sandbox`) | Google Chrome for Testing (resigned) | 256.1 | 112.6 | 778.03 | 911.36 | 311.4 | 965.61 | 332.2 | 6 |
| `resign-runtime` (ad-hoc + `--options runtime`) | — | — | — | — | — | — | — | — | **launch failed** |

Additional context:

| Mode | After-launch browser RSS MB | After-launch sidecar footprint MiB | UA | WebGL renderer |
|---|---:|---:|---|---|
| `headless-default` | 159.9 | 134.0 | `HeadlessChrome/148.0.7778.96` | ANGLE Vulkan SwiftShader |
| `headless-full` | 455.5 | 212.8 | `HeadlessChrome/148.0.0.0` | ANGLE Metal (Apple M2) |
| `headless-new` | 453.5 | 212.4 | `HeadlessChrome/148.0.0.0` | ANGLE Metal (Apple M2) |
| `offscreen-headed` | 456.5 | 212.4 | `Chrome/148.0.0.0` | ANGLE Vulkan SwiftShader (`--disable-gpu`) |
| `offscreen-headed-gpu` | 456.6 | 212.4 | `Chrome/148.0.0.0` | ANGLE Metal (Apple M2) |

Observations:

- **Headless default uses the headless shell.** `chromium.launch({headless:true})` with no `executablePath` used `/tmp/poc-sidecar/browsers/chromium_headless_shell-1223/.../chrome-headless-shell`, which is why `apps/session/browser.ts`/`scripts/mystery-box-blackbox.ts` must pass `executablePath` (or `channel: "chromium"`) if the 199.61 MB headless shell is to be omitted. With `executablePath` set to full Chrome, `headless:true` uses the full binary and works.
- **Process structure differs.** Headless shell: browser-main + 1 renderer + 1 utility + 1 GPU process (4). Full Chrome: browser-main + **2 renderers** (one is a spare; CDP `Target.getTargets` shows only the single `about:blank` page) + **2 utilities** (`storage.mojom.StorageService`, `network.mojom.NetworkService`) + 1 GPU process (6). That is why full Chrome's RSS is ≈3× the headless shell's.
- **RSS sum double-counts shared framework pages.** The 228.13 MB framework binary is mapped by every process; summing `ps -o rss=` across 6 processes inflates the total. `footprint -p` reports 110.9 MiB for the browser tree after launch and 200–230 MiB with a page, vs 445–818 MB summed RSS. Both numbers are reported in the evidence; budget evaluation uses the requested `ps -o rss=` metric.
- **Idle definition:** browser launched + one `about:blank` page, settled 2.5 s. "After launch" (before page creation) is also recorded: full Chromium browser footprint ≈110 MiB + Node ≈102 MiB = **≈212 MiB**; with a blank page it rises to **305–321 MiB** (sidecar total).
- **Loaded definition:** local test page loaded, JS/canvas result observed, settled 1.5 s.
- **Sandbox:** all full-Chrome modes ran with `chromiumSandbox: true`; process arguments contained no `--no-sandbox`. The original and ad-hoc resigned copies both worked sandboxed. `headless-default` matches `mystery-box-blackbox.ts`'s default (Playwright sandbox disabled) and therefore shows `--no-sandbox` in its process args.
- **UA and headless detection:** headless shell reports `HeadlessChrome/148.0.7778.96`; full Chrome `headless:true` and `--headless=new` report `HeadlessChrome/148.0.0.0`; offscreen headed reports normal `Chrome/148.0.0.0`. `mystery-box-blackbox.ts` overrides the UA to a Chrome 131 macOS string, but the underlying engine still exposes headless characteristics; Tongdun/NetEase server acceptance is **not tested — S4 FAIL (blocked on S5)**.
- **Offscreen headed caveat:** `--window-position=-3000,-3000` kept the page functional, but this test did **not** verify that the window is invisible to Mission Control/Dock/Cmd-Tab or never receives focus. On macOS, a headed Chrome window still registers with WindowServer. Hiding/activation policy for renewal needs a separate test if the sidecar path is chosen.
- **Timing:** `launchMs` is `chromium.launch()` resolution; `pageReadyMs` is `page.goto()` start to `window.__TEST_RESULT__`. `totalToInteractive` in the raw JSON includes deliberate 1 s + 2.5 s + 1.5 s settle sleeps and is not used for the budget.

---

## 7. Bundle layout, nested helpers, codesign, and notarization **[M]/[X]**

Chrome for Testing app: `/tmp/poc-sidecar/browsers/chromium-1223/chrome-mac-arm64/Google Chrome for Testing.app`
Info.plist: `CFBundleIdentifier=com.google.chrome.for.testing`, `CFBundleShortVersionString=148.0.7778.96`, `CFBundleVersion=7778.96`.
Bundle size: 356,272,505 bytes = **356.27 MB / 339.77 MiB** (326 files; `du -sk` 348,956 KiB).

### 7.1 Nested code layout

| Item | Bytes | Notes |
|---|---:|---|
| `Contents/MacOS/Google Chrome for Testing` | 68,624 | Main stub executable |
| `Google Chrome for Testing Framework.framework` | 354,088,276 | Framework bundle |
| └ `.../Google Chrome for Testing Framework` | 228,134,656 | Framework Mach-O |
| `.../Helpers/Google Chrome for Testing Helper.app` | 71,361 | Nested helper app |
| `.../Helpers/Google Chrome for Testing Helper (Alerts).app` | 1,529,203 | Nested helper app (largest due to resources) |
| `.../Helpers/Google Chrome for Testing Helper (GPU).app` | 71,379 | Nested helper app |
| `.../Helpers/Google Chrome for Testing Helper (Renderer).app` | 71,403 | Nested helper app |
| `.../Helpers/web_app_shortcut_copier` | 33,488 | Loose Mach-O helper |
| `.../Helpers/chrome_crashpad_handler` | 1,558,208 | Loose Mach-O helper |
| `.../Helpers/app_mode_loader` | 1,008,544 | Loose Mach-O helper |
| `.../Libraries/libEGL.dylib` | 91,952 | Nested dylib |
| `.../Libraries/libGLESv2.dylib` | 6,823,296 | Nested dylib |
| `.../Libraries/libvk_swiftshader.dylib` | 16,524,720 | Nested dylib |
| `.../Libraries/WidevineCdm/_platform_specific/mac_arm64/libwidevinecdm.dylib` | 20,183,440 | Nested dylib (Widevine; not needed for login, trimming untested) |

`codesign --force --sign -` must treat each of these as nested code; `--deep` alone is not sufficient for notarization and was not used for the nested-first test.

### 7.2 Original upstream signature

- Chrome for Testing 148 from the Playwright CDN is **adhoc / linker-signed** (`flags=0x20002(adhoc,linker-signed)`), not Developer ID signed.
- `codesign --verify --deep --strict` → **rc 1**: `code has no resources but signature indicates they must be present`.
- `spctl --assess --type execute` → **rc 1** with the same message.
- Therefore a bundled Chromium copy must be re-signed before it can even pass strict verification. **[M]**

### 7.3 Ad-hoc nested-first re-sign (`resign.sh adhoc`) — **PASS**

Order: 4 dylibs → 3 loose helpers → 4 helper `.app` bundles → framework → main `.app` (13 items; all `codesign` rc 0):

```bash
codesign --force --sign - --timestamp=none <dylibs>       # 4
codesign --force --sign - --timestamp=none <loose-helper> # 3
codesign --force --sign - --timestamp=none <helper.app>   # 4
codesign --force --sign - --timestamp=none <framework>
codesign --force --sign - --timestamp=none <main.app>
codesign --verify --deep --strict --verbose=2 <main.app>
```

- `codesign --verify --deep --strict` → **rc 0**: `valid on disk`, `satisfies its Designated Requirement`.
- Main identifier: `com.google.chrome.for.testing`; flags `0x2(adhoc)`; designated requirement `cdhash H"9e99d135..."` (changes on every rebuild, like `scripts/sign-mac.mjs` warns for Electron).
- `spctl --assess --type execute` → **rc 3 / rejected** (expected: ad-hoc is not notarized).
- Both resigned copies (`resigned-headless-full`, `resigned-offscreen-headed`) launched, passed JS/canvas/WebGL, ran sandboxed, and left 0 orphan processes. **[M]**

### 7.4 Stable designated requirement (`resign.sh stable`) — **PASS (local), Gatekeeper rejected**

Re-signing the main app with the repo's pattern (`--identifier local.niomate.app --requirements '=designated => identifier "local.niomate.app"'`, matching `scripts/sign-mac.mjs`) also verifies (`rc 0`) with `designated => identifier "local.niomate.app"`; `spctl` still rejects ad-hoc (`rc 3`). This preserves a stable local identity for keychain-style authorization across rebuilds, but it is not a distribution signature. **[M]**

### 7.5 Ad-hoc + hardened runtime (`resign.sh runtime`) — **FAIL to launch**

- `codesign --options runtime` with ad-hoc signing verifies on disk (`flags=0x10002(adhoc,runtime)`, verify rc 0), but **launch fails**:
  `dlopen(...Google Chrome for Testing Framework): ... not valid for use in process: mapping process and mapped file (non-platform) have different Team IDs`
- Hardened runtime's library validation rejects the ad-hoc framework. It requires Developer ID with a matching Team ID across all nested code, or the `com.apple.security.cs.disable-library-validation` entitlement (not appropriate for distribution).
- This means ad-hoc signing is only viable for local/self-built use; hardened runtime + notarization needs Developer ID. **[M]**

### 7.6 Notarization requirements — **NOT TESTED [X]**

No Developer ID Application certificate exists on this machine; `notarytool` submission and stapling were **not** run. For distribution the sidecar would require:

1. Apple Developer Program membership and a **Developer ID Application** certificate (Team ID).
2. Inside-out signing with the **same Team ID**, `--options runtime`, and a secure timestamp for every nested item: 4 dylibs, 3 loose helpers, 4 helper `.app` bundles, the framework, the main `.app`, **the Node binary**, and any other sidecar executable.
3. No reliance on `--deep` for notarization; `codesign --verify --deep --strict` must pass for every bundle.
4. Submission via `xcrun notarytool submit <zip|pkg|dmg> --wait` with an app-specific password or API key, then `xcrun stapler staple`.
5. Gatekeeper assessment (`spctl --assess --type execute`) accepted on a clean machine.
6. Tauri packaging: `externalBin` supports only single executables, so `Chromium.app` + helpers + framework cannot be declared as `externalBin`; they must ship as Tauri resources and be signed/notarized as part of the app bundle. `scripts/sign-mac.mjs`'s current `--deep` + ad-hoc stable-requirement flow is Electron-specific and insufficient for notarization.

---

## 8. Plain Node reuse of login and Black-Box scripts **[M]/[C]**

Run under `tsx` in plain Node (`process.versions.electron === undefined`), from `/tmp/poc-sidecar/scratch` so `playwright-core` resolves:

```bash
/tmp/poc-sidecar/scratch/node_modules/.bin/tsx \
  /Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/check-plain-node.mjs \
  --scripts-root /Users/kale/NIO-Mate-poc \
  --scratch-dir /tmp/poc-sidecar/scratch \
  --chromium-exe "/tmp/poc-sidecar/browsers/chromium-1223/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing" \
  --page /Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/test-page.html \
  --out /tmp/poc-sidecar/logs/plain-node.json
```

### 8.1 Results

| Entry | tsx (plain Node) | Native Node 22.24 (type stripping) | Electron imports in import graph |
|---|---|---|---|
| `scripts/nio-login.ts` | **PASS** — 16 exports; all checks true | **FAIL** — `ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX` (`TypeScript parameter property is not supported in strip-only mode` in `NioLoginError`) | none (4 files, only `node:crypto`) |
| `scripts/mystery-box-blackbox.ts` | **PASS** — 9 exports; checks true; manual + Playwright paths work | **FAIL** — `ERR_MODULE_NOT_FOUND` for `./nio-mystery-box.js` (TS `.js` specifier not rewritten) | one **dynamic** ref at line 141: `nodeRequire("electron")` inside `electronBlackbox`, gated by `process.versions.electron` at line 227; not executed in plain Node |
| `electron/nio-account.ts` | **FAIL** — `Cannot find package 'electron'` | **FAIL** — same | **static** `import { BrowserWindow, ipcMain, session, type Cookie } from "electron"` at line 3 (plus the dynamic ref via blackbox) |
| `apps/session/browser.ts` | not executed | not executed | none (5 files; `playwright-core` + `scripts/nio-session.js`) |

`scripts/nio-login.ts` checks under tsx: `normalizeMobile("138-0013 8000")`, `isValidMobile`, `pepperForPassword` (32 chars), `hashPassword` (64 hex), `encryptPasswordWithKey` (RSA-OAEP variant with a locally generated key), `extractNioLogin` — all true. Its dependency graph is 4 files with only `node:crypto`.

`scripts/mystery-box-blackbox.ts` checks under tsx: `lotteryPageUrl`, `channelUserAgent("iOS")`, `tongdunLoaderScript` — all true. Manual override (`NIO_MYSTERY_BOX_BLACKBOX`) works. A Playwright probe on a local `127.0.0.1` page with `NIO_CHROMIUM_PATH` set to the bundled Chrome launched Chromium under plain Node and **returned a 26-character Black-Box value in 1,428 ms** (the page loaded `palm.nio.com/static/fm.js`, which called `window._fmOpt.success`). This is a **client-side generation result only — not server acceptance**. **[M]/[P]**

### 8.2 Blocking Electron imports and other reuse gaps

- **`electron/nio-account.ts` is the Electron-bound module.** It statically imports `electron` (line 3) and contains `visitSite` (`BrowserWindow`, `session.fromPartition`, cookie observers, navigation guards, `clearStorageData`), `seedSiteCookie` (`isolated.cookies.set`), and the `nio:account` IPC handler. It cannot be imported in plain Node. A sidecar must reimplement these with Playwright: browser context/window, `context.cookies(site)`, `context.addCookies([...])` for `seedSiteCookie`, `storageState`, and its own IPC transport.
- **§7.3 item 5 split:** the native SMS/password gateway (`requestLoginCode`, `loginWithSms`, `loginWithPassword`, `hashPassword`/pepper, hybrid OAEP, `extractNioLogin`) is pure Node in `scripts/nio-login.ts` and runs under plain Node via tsx/esbuild. `seedSiteCookie` and `SavedLogin.token` injection are **not** in `scripts/nio-login.ts`; they live in Electron-only `electron/nio-account.ts` (lines 155–165) and must be rebuilt for either the sidecar (Playwright `context.addCookies` with `.nio.cn`, `/`, secure, `sameSite: "lax"`, expiry `floor(expiresAt/1000)` or now+604800) or WKWebView (`WKHTTPCookieStore`).
- **`scripts/mystery-box-blackbox.ts` lazy Electron path:** `nodeRequire("electron")` at line 141 is only called when `process.versions.electron` is truthy (line 227). In plain Node it takes the `playwrightBlackbox` branch. **However**, `playwrightBlackbox` resolves the executable as `NIO_CHROMIUM_PATH || (/usr/bin/chromium exists ? "/usr/bin/chromium" : undefined)` and otherwise falls back to `channel: "chrome"` (system Google Chrome). On macOS without system Chrome this fails; the sidecar must set `NIO_CHROMIUM_PATH` to the bundled full Chrome executable.
- **`apps/session/browser.ts` has no Electron imports but is Linux/Docker-shaped:** it hardcodes `/usr/bin/chromium`, spawns `Xvfb` and `x11vnc`, and uses `process.send` for IPC. A macOS sidecar needs a native headed/offscreen window (no Xvfb/x11vnc/noVNC), a bundled executable path, and the length-framed stdio or local Unix-socket protocol required by the migration plan (§7.3/§7.5 notes). It imports `parseWebLogin` from `scripts/nio-session.js`, which per the plan/desktop spec should be copied into the sidecar so Phase 6 can delete `scripts/`.
- **Other Electron imports** (outside the login/Black-Box path): `electron/main.ts:1`, `electron/preload.ts:1`, `electron/tray.ts:1`, `electron/tray-panel.ts:1`, `electron/tray-preload.ts:1`. These are the Electron app shell and do not block sidecar reuse of login/Black-Box code.
- **TypeScript execution:** native Node 22.24 strip-only mode is not sufficient (parameter properties in `NioLoginError`; `.js` import specifiers). Use `tsx` or pre-bundle with esbuild (the Dockerfile already uses esbuild with `--platform=node`). The sidecar JS bundle size was not added to the payload totals; it is expected to be small (< 1 MB).

---

## 9. Budget thresholds and PASS/FAIL summary

Proposed thresholds (same as in the evidence JSON `budget.thresholds`):

| Metric | Threshold | Rationale |
|---|---:|---|
| Uncompressed payload total | ≤ 600 MB | Keeps the Tauri app + sidecar within a reasonable installer/download footprint for a small utility. |
| Compressed (zip) payload total | ≤ 250 MB | Download/update payload budget. |
| Idle RSS (sidecar total, `ps -o rss=` sum) | ≤ 300 MB | Requested budget; note RSS sum double-counts shared framework pages. |
| Loaded RSS (sidecar total) | ≤ 450 MB | Headroom for a live page during login/renewal. |
| Launch time | ≤ 5,000 ms | Sidecar start should not block login UX. |
| Page ready | ≤ 2,000 ms | Local navigation + JS execution. |
| Ad-hoc codesign verify | must pass | Required for local execution after bundling. |
| Notarization / Gatekeeper | required to publish | Apple distribution requirement. |

Measured verdicts:

| Metric | Result | Evidence |
|---|---|---|
| Uncompressed | **CONDITIONAL** — default FAIL (684.11 MB); trimmed PASS (484.49 MB); Homebrew full FAIL in MB (627.39) / PASS in MiB (598.33) | `sizes.uncompressed`, `budget.evaluations.uncompressed` |
| Compressed | **CONDITIONAL** — default zip FAIL (297.19 MB); trimmed zip PASS (206.63 MB); upstream archives FAIL (325.39 MB) | `sizes.compressed`, `budget.evaluations.compressed` |
| Idle RSS | **FAIL** — full Chromium sidecar 900.87–916.47 MB (browser tree 767.49–783.14 MB); headless-shell sidecar 389.55 MB (browser tree 256.39 MB PASS but cannot show visible login). Physical footprint: 305–321 MiB with blank page, ≈212 MiB before page. | `budget.evaluations.idleRss` |
| Loaded RSS | **FAIL** — full Chromium 958.86–974.50 MB; physical footprint 329.4–342.1 MiB. Headless shell 436.03 MB PASS (footprint 170.8 MiB). | `budget.evaluations.loadedRss` |
| Launch / page ready | **PASS** — 257–826 ms warm (2,046 ms cold resigned), page ready 83–165 ms | `budget.evaluations.timing` |
| Ad-hoc signing | **PASS** — 13 nested items, verify rc 0; `spctl` rejects (expected) | `budget.evaluations.signing` |
| Hardened runtime ad-hoc | **FAIL** — verifies, does not launch (Team ID / library validation) | `resign.hardenedRuntimeAdhoc`, `budget.evaluations.signing` |
| Notarization | **UNKNOWN** — not tested; no Developer ID | `resign.notarization` |
| Plain Node reuse | **PASS with tsx** for `nio-login.ts` and `mystery-box-blackbox.ts`; **FAIL** native strip-only; **FAIL** `electron/nio-account.ts` | `plainNode`, `electronImports` |
| Real NIO acceptance | **FAIL (S4)** — not executable: login, renewal, Tongdun Black-Box server acceptance blocked on `BrowserLoginProvider` (S5 FAIL) + budget/notarization. The raw JSON fields were recorded by the script as `PENDING_USER` and are annotated to FAIL/S4 (`acceptance_annotation`; original values preserved) | `acceptance`, `acceptance_annotation`; `evidence/results.json` S4 |

**Overall gate: FAIL as written.** The decision inputs for D1:

- If the ADR keeps a 600 MB / 250 MB size budget, the sidecar must ship the **trimmed Chromium-only** payload (omit the 199.61 MB headless shell; force full Chrome via `executablePath` everywhere, including `mystery-box-blackbox.ts` via `NIO_CHROMIUM_PATH`) and pre-bundle the TS sidecar code.
- If the ADR keeps the 300 MB idle-RSS budget under `ps -o rss=`, the full Chromium sidecar fails by ~3×. Even under summed physical footprint it is 305–321 MiB idle with a blank page (≈212 MiB before page creation), so a 300 MB threshold is borderline; the metric and threshold need an explicit decision.
- Ad-hoc signing works for local/self-built use; hardened runtime and notarization require a Developer ID (and matching Team ID for all nested code). Without that, the sidecar can only be distributed ad-hoc (Gatekeeper rejects it on other machines).
- The 400 MB+ Electron login helper remains a fallback if the sidecar RSS/size budget is judged unacceptable; the plan explicitly allows keeping Electron for one release rather than sacrificing login reliability.

---

## 10. Risks and open items

1. **RSS metric ambiguity:** `ps -o rss=` sum over 6 Chrome processes counts shared framework pages repeatedly. If the ADR adopts physical footprint, full Chromium is ≈212 MiB after launch, 305–321 MiB idle with a blank page, 329–342 MiB loaded. Budget must state the metric. **[M]**
2. **Headless detection / server acceptance:** headless modes expose `HeadlessChrome` UA and (with `--disable-gpu`) SwiftShader; offscreen headed exposes normal `Chrome/148.0.0.0`. The local fm.js probe returned a value (rerun 2296 ms; first run 1428 ms), but Tongdun/NetEase/login server acceptance is **FAIL (S4)** — not executable because the sidecar provider is unimplemented (S5 FAIL); the raw JSON `PENDING_USER` fields are annotated to FAIL/S4 in `acceptance_annotation`. The plan warns `--headless=new` may be detected. **[P]**
3. **Offscreen window semantics on macOS:** `--window-position=-3000,-3000` works for page execution, but visibility in Dock/Mission Control/Cmd-Tab and focus behavior were not tested. No Xvfb/x11vnc exists on macOS; a hidden headed renewal window needs a native test. **[X]**
4. **Notarization / Developer ID:** not tested. Ad-hoc + hardened runtime fails to launch (library validation); all nested helpers, dylibs, framework, main app, and the Node binary need Developer ID signing with the same Team ID, hardened runtime, timestamp, notarization, and stapling. **[X]**
5. **Tauri packaging:** `externalBin` accepts single executables only; Chromium `.app` + helpers + framework must be bundled as resources and signed/notarized inside-out. `scripts/sign-mac.mjs` is Electron-specific (`--deep` + ad-hoc stable requirement) and insufficient for notarization. **[C]**
6. **Sidecar code gaps:** `apps/session/browser.ts` hardcodes `/usr/bin/chromium`, spawns Xvfb/x11vnc, and uses `process.send`; `scripts/mystery-box-blackbox.ts` falls back to system Chrome `channel: "chrome"` when `NIO_CHROMIUM_PATH` is unset; `electron/nio-account.ts` (visitSite, seedSiteCookie, IPC) is Electron-bound; `parseWebLogin` must be copied into the sidecar. None of these is an Electron import in `nio-login.ts`/`mystery-box-blackbox.ts`, but all need work before sidecar reuse. **[C]**
7. **Native Node execution:** Node 22.24 strip-only mode fails both scripts; the sidecar must bundle `tsx` or pre-bundle with esbuild. Native type stripping also does not rewrite `.js` → `.ts` specifiers. **[M]**
8. **Payload trimming not yet exercised end-to-end:** the trimmed 484.49 MB / 206.63 MB payload was measured and the full-binary `headless:true` mode was launched, but `playwright-core install --no-shell` and a sidecar launch with the headless shell directory absent were not separately run. The headless shell directory can be deleted or omitted; Playwright resolves `executablePath` before the default browser path. **[C]/[X]**
9. **Widevine / unused resources:** `libwidevinecdm.dylib` (20.18 MB) is likely unnecessary for login; trimming was not tested. **[X]**
10. **Cold-start timing:** one cold launch was 2,046–2,377 ms (first run after copy); warm launches were 257–826 ms. Budget of 5,000 ms passes either way. **[M]**

---

## 11. Artifacts

| Artifact | Path |
|---|---|
| Evidence JSON | `/Users/kale/NIO-Mate-poc/poc/tauri-poc/evidence/sidecar-budget.json` |
| Scripts | `/Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/` (`measure.sh`, `launch-test.mjs`, `check-plain-node.mjs`, `resign.sh`, `collect.py`, `test-page.html`) |
| Raw logs | `/tmp/poc-sidecar/logs/` |
| Full zip | `/tmp/poc-sidecar/work/sidecar-full.zip` (297.19 MB) |
| Trimmed zip | `/tmp/poc-sidecar/work/sidecar-min.zip` (206.63 MB) |
| Ad-hoc resigned app | `/tmp/poc-sidecar/work/resign-adhoc/Google Chrome for Testing.app` |
| Stable-requirement app | `/tmp/poc-sidecar/work/resign-stable/Google Chrome for Testing.app` |
| Hardened-runtime ad-hoc app | `/tmp/poc-sidecar/work/resign-runtime/Google Chrome for Testing.app` |
| Playwright browsers | `/tmp/poc-sidecar/browsers/` |
| Official Node | `/tmp/poc-sidecar/downloads/official-node/` |

No files in `/Users/kale/NIO-Mate` or other POC source files were modified; only `poc/tauri-poc/sidecar/`, `poc/tauri-poc/notes/sidecar-budget.md`, `poc/tauri-poc/evidence/sidecar-budget.json`, and `/tmp/poc-sidecar` were written.
