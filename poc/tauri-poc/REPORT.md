# NIO Mate Phase 2 Tauri v2 POC — 验证报告（REPORT）

> 日期：2026-12-24（round-4 证据对账 2026-12-25T00:28:07Z） · 工作树：`/Users/kale/NIO-Mate-poc`（分支 `feat/tauri-poc`，HEAD `6929cbf78b6eead58277143d9f236b315cb1c800`）
> 主仓库：`/Users/kale/NIO-Mate` 全程未改动（`git status --porcelain` 为空，分支 `main`，HEAD `6929cbf`）
> 证据基线：`poc/tauri-poc/evidence/results.json`（`generated_at_utc: 2026-12-25T00:28:07Z`，schema `nio-mate-tauri-poc-verification-results-v1`；round-4 对账后（round-3 全量重跑证据保留）矩阵 PASS 13 / PENDING_USER 15 / FAIL 42 / BLOCKED 0）
> 输入依据：`docs/rust-tauri-migration-plan.md` §5（Phase 2）、§7.3、§13；`poc/tauri-poc/notes/desktop-spec.md`；`notes/tauri-api.md`；`notes/sidecar-budget.md`；`notes/build-core.md`；`notes/build-tray.md`
> 相关 ADR 草案：`docs/adr/0008-d1-desktop-login.md`（D1 登录）、`docs/adr/0009-d2-desktop-origin.md`（D2 origin）、`docs/adr/0010-d1-chromium-sidecar-budget.md`（D1 sidecar 预算）、`docs/adr/0011-d4-macos-release-packaging.md`（D4 打包/签名/公证）、`docs/adr/0012-d5-identifier-datadir-migration.md`（D5 identifier/userData/迁移）、`docs/adr/0013-f1-notification-degradation.md`（F1 通知点击降级）——**均为 Status: Proposed（未裁决）**，不改变本报告记录的验证状态，也不将 D1/D2/D4/D5/S6/F1 改判为 PASS

## 0. 结论摘要

1. **自动化验证（round-4 重建 + 证据对账，2026-12-24 20:50–21:20Z / 本地 2026-12-25 04:50–05:20；round-3 全量重跑证据保留）**：`cargo test`（**35 passed / 0 failed**；新增 `login::tests::hold_open_gate_only_visible_interactive_and_env_one`）、`cargo build`（Finished dev in **5.32s**，debug **33,378,512 B**，mtime 2026-12-24T21:13:40Z / 本地 05:13:40）、`cargo build --release --features custom-protocol`（Finished release in **14.66s**，release **13,977,328 B**，mtime 2026-12-24T21:13:55Z / 本地 05:13:55），完整构建输出与计时均保存在 `evidence/cargo-build.log` / `evidence/cargo-release-build.log`。round-4 在当前二进制上刷新：`cookie-js-http` 26/26（8746 ms）、`login-capture` 12/12（9936 ms，自动关闭 56.6 ms、`window_closed=true`）、`login-lifecycle` 10/10（56927 ms）、`ui-commands` 10/10（4228 ms）、release 3 项冒烟（9/9 214 ms、5/5 199 ms、26/26 8698 ms，`is_dev=false`）、`POC_OPEN_DEVTOOLS=1` 钩子检查 12/12（`devtools_open=true`，仍自动关闭 65.2 ms）、`POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1` 的 `hold-open-check` debug **6/6**（`hold_open=true`、捕获保持 60.0 ms、捕获后 1500 ms 窗口仍打开、保持期间业务 IPC 仍被 ACL 拒绝、手动关闭 62.4 ms 内以 `cookie-change` ok=true 完成）、release `hold-open-check` **3/3**（两个 env 均设置仍被编译期忽略，`devtools_open=false`、`is_inspectable=false`、62.2 ms 自动关闭）、`login-lifecycle`（两个 env）10/10（隐藏续期不受影响）、**忙端口回退** `origin-http` 9/9（dummy TCP listener 占用 127.0.0.1:17659、未设 `POC_FORCE_PORT_FALLBACK` → 随机端口 **63737**，`used_preferred=false`，`forced_fallback_env=null`）。round-3 证据保留（其源模块 round-4 未改动，时间戳 17:29–18:20Z 早于 round-4 二进制）：`cookie-clear` 14/14、`cookie-rotation` 7/7、`cookie-inject` 9/9、6 组持久化 set/verify（真实 SIGKILL，set exit 137，verify exit 0）、`origin-http` 首选端口 17659 9/9（`used_preferred=true`）、forced fallback 9/9（端口 62604）、`origin-custom` 5/5、`tray` 28/28、`nio-probe` 2/2（status=LOADED，207 resources / 18 domains）、交互路由冒烟（首选端口 17659；SIGTERM → exit 143）、环境采集与 8 域 TLS 基线（18:20:03Z，8/8 `Verify return code: 0 (ok)`，`evidence/verification/logs/tls-baseline.log`）；sidecar 预算重测保持整改前结果（sidecar 未改动，其 raw acceptance 字段已标注为 S4 FAIL）。除交互冒烟按设计 SIGTERM（exit 143）、持久化 set 按设计 SIGKILL（exit 137）与端口空闲时 `lsof` exit 1（无监听）外，所有命令 exit 0。
2. **矩阵计数（与 `results.json.matrix` 一致，共 70 行）**：**PASS 13 / PENDING_USER 15 / FAIL 42 / BLOCKED 0**。`nio-probe`（重跑）成功加载 `https://www.nio.cn/`（`status: LOADED`，207 resources / 18 domains），因此没有网络导致的 BLOCKED 行。
3. **关键闸门与分类修正**：
   - **仍为 PENDING_USER（15 行，均可由用户执行，见 §6）**：L2、L7、P1–P5、A1–A4、R1、R9、T2（全屏 Space 视觉确认）、D1（决策）。其中 R9 的完整 token 检索/注入程序在 round 4 已可执行（debug 二进制 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 保持可见登录窗口打开后读取，见 §6.8）；在用户实际完成检索与注入前 R9 保持 PENDING_USER。
   - **不可由真实账号关闭、已改为 FAIL**：R7（无自动续期调度器，仅手动 `Renew A/B (hidden)` 按钮）、A5（原生短信/密码登录网关未实现，与 A6/A7 一致）、R3（轮换事务未实现；两账号登录 + Store A/B 隔离为可执行子项）、R6（控制器级 `renewal_change` rotated/extended/unchanged 已实现并在证据中记录，但账号级状态文案、`lastRenewedAt`/rejected 与真实账号 live extended-expiry 未实现；真实隐藏续期为可执行子项）、S4（sidecar `BrowserLoginProvider` 未实现）。
   - **修正 PASS 过度声明**：L4（仅 macOS 27 实测；macOS 14 最低版本与 <14 分支未执行）、L6（已新增 removed-cookie 运行时测试，但 250 ms 轮询快照差分不报告 removed 事件）、T1（`window_options` 已改为运行时内省，但无白闪未断言、`skip_taskbar`/`maximizable`/`rounded_corners` 无直接回读）、T12（无 Electron 参考/像素 diff、无白闪测试/签署视觉检查）→ **FAIL**；T2 → **PENDING_USER**。L1 因**可见**交互登录窗口的运行时内省（`login_window_visible_introspected`：window_visible=true、key/main=true、app_is_active=true、is_inspectable=true）、隐藏窗口内省、preload globals 缺失、Electron webPreferences 对应事实（无 app message handlers）与 `backgroundThrottling` 运行时证据而保持 **PASS**。
   - **Chromium sidecar**：**总体预算闸门 FAIL**（S1/S2 FAIL）；S3 签名布局 **PASS**（ad-hoc 13 项 verify rc 0；`spctl` rc 3、hardened-runtime ad-hoc 启动 FAIL、公证未测/UNKNOWN）；S4/S5/S6 FAIL。
   - **决策行**：D1 **PENDING_USER**（ADR 0008/0010 为 Proposed，等待真实登录闸门；ADR 0008 已按当前矩阵刷新并记录 G1–G4/S1–S4 的 PASS/FAIL 输入）；D2/D4/D5 **FAIL**（ADR 0009/0011/0012 为 Proposed，未裁决）。
   - **延后项 F1–F8**：**FAIL**，证据逐行标注 `DEFERRED:` 处置与理由（计划 §5 Phase 2 项 8 “可后置，见 Phase 5”）。F1 与计划 §7.1 “桌面端点击回调是已知缺口，Phase 2 验证”的冲突已显式记录：POC 未实现点击回调/`Notification.isSupported()`；Phase 2 降级决策已写入 `docs/adr/0013-f1-notification-degradation.md`（Proposed，待批准；计划依据为 §7.1 第 418 行与 §11 风险 5 第 561 行），实现与验证仍未完成，属残余缺口，不静默延后。
4. **不夸大**：下文每个 PASS 均可对应 `results.json.matrix` 中同 ID 的 `status: "PASS"` 与所列证据文件；ADR 0008–0013 均为 Proposed，不将 S6/D1/D2/D4/D5/F1 或任何 PENDING_USER/FAIL 行改判为 PASS。

---

## 1. 环境（Environment）

来源：`results.json.environment`、`evidence/cargo-build.log` / `evidence/cargo-test.log` / `evidence/cargo-release-build.log`、`stat`（2026-12-25 本地 / 2026-12-24 UTC）、`evidence/verification/logs/environment.log`（refreshed 2026-12-25T00:28:07Z）、`evidence/verification/sidecar-budget-rerun.json.environment`。

| 项 | 值 |
|---|---|
| 操作系统 | macOS 27.0（Build 26A428），Darwin 27.0.0（arm64）；宿主 `Mac-mini.local`，Apple M2（Mac14,3），8 CPU，16 GiB RAM |
| 内核 / 架构 | Darwin 27.0.0 arm64 |
| Rust | 当前二进制构建工具链：`rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)`；`cargo 1.100.1 (3acc79c0c 2026-11-05) (Homebrew)`；`Cargo.toml` 固定 `rust-version = "1.95"`（较早一轮用 1.95.0 构建，工具链漂移已记录在 `environment.log`） |
| WebKit / Safari | `WebKit CFBundleVersion 22625.1.29.11.27`（macOS 27.0）；`Safari 27.0` |
| Node（sidecar 测量脚本） | `v22.24.0`（npm 10.9.9）；当前机器为 Homebrew 动态构建（67 KB stub + `libnode` + 14 个 dylib），非可搬迁单文件 |
| 工具链缺口 | 无 Tauri CLI、无 Xcode（仅 Command Line Tools）、无 Developer ID Application 证书（公证未测） |
| POC 包 | `nio-mate-tauri-poc` v0.1.0，identifier `local.niomate.tauri-poc`，`productName: "NIO Mate Tauri POC"`，`bundle.active: false`，`bundle.macOS.minimumSystemVersion: "14.0"` |
| Tauri / wry / tao | `tauri 2.13.1`、`tauri-build 2.8.1`、`wry 0.58.2`、`tao 0.38.0` |
| 其他关键 crate | `tray-icon 0.27.0`、`window-vibrancy 0.9.0`（直连）+ `0.8.1`（tauri 传递）、`objc2 0.6.5`、`objc2-app-kit / objc2-foundation / objc2-web-kit 0.3.2`、`block2 0.6.2`、`serde 1.0.230`、`serde_json 1.0.157` |
| Cargo features | release 构建启用 `custom-protocol`；`tauri` features：`tray-icon`、`macos-private-api`（`app.macOSPrivateApi: true`）；`objc2-app-kit` features 含 `NSColor`；`objc2-web-kit` features 含 `WKPreferences`、`WKUserContentController`、`WKUserScript`（运行时内省） |
| GUI 会话 | Aqua（tray autotest 与 `screencapture` 成功）；单显示器 3440×1440 @ scale 1.0，work area `(0,30) 3440×1320` |
| 端口 17659 | round-3 运行时**空闲**（`lsof` exit 1，无监听；早先 12:03Z 快照中的 NIO-Dash 进程已不在）；round-3 debug 自动测试绑定首选端口 **17659**（`used_preferred=true`），`POC_FORCE_PORT_FALLBACK=1` 使用 62604。round 4 主动验证忙端口：dummy TCP listener 占用 127.0.0.1:17659（PID 50051）时，未设 env 的 `origin-http` 绑定随机端口 **63737**（`used_preferred=false`、`forced_fallback_env=null`、9/9）；listener 已终止，之后 `lsof` exit 1 |
| 二进制 | debug：`target/debug/nio-mate-tauri-poc` = **33,378,512 bytes**（mtime 2026-12-24T21:13:40Z / 本地 2026-12-25 05:13:40）；release（custom-protocol）：`target/release/nio-mate-tauri-poc` = **13,977,328 bytes**（mtime 2026-12-24T21:13:55Z / 本地 05:13:55）（round-4 重建；`evidence/cargo-build.log` / `cargo-release-build.log`） |
| 工作树 / 分支 | `/Users/kale/NIO-Mate-poc`，分支 `feat/tauri-poc`，HEAD `6929cbf`，`status_porcelain` 含未跟踪的 `docs/adr/0008`–`0013` 与 `?? poc/`；`/Users/kale/NIO-Mate` 干净、`main`、HEAD `6929cbf`、`untouched: true` |

环境日志：`evidence/verification/logs/environment.log`（refreshed 2026-12-25T00:28:07Z：`sw_vers`、`uname -a`、`rustc/cargo/node --version`、WebKit/Safari 版本、Cargo.lock 版本、Cargo.toml、当前二进制大小/mtime、35 passed、完整构建日志与 round-4 新日志清单）；git 状态：`evidence/verification/logs/git-state.log`（初始快照）与 `git-state-final.log`（round-3 刷新，git 状态未变）；当前构建/测试日志：`evidence/cargo-test.log`（35 passed；副本在 `evidence/verification/logs/cargo-test.log`）、`evidence/cargo-build.log`（Finished dev in 5.32s）、`evidence/cargo-release-build.log`（Finished release in 14.66s）。

---

## 2. 构建内容（What was built）

POC 位于 `/Users/kale/NIO-Mate-poc/poc/tauri-poc`，是一个**纯 cargo 构建**的 Tauri v2 macOS 应用（无 Tauri CLI、无 `.app` 打包 / Info.plist / 签名 / 公证）。按 `notes/build-core.md` 与 `notes/build-tray.md`（及本次代码整改）：

| 模块 / 文件 | 内容 |
|---|---|
| `src/parse_web_login.rs` | `parseWebLogin` 的 Rust 移植（JS `decodeURIComponent`、`??`、`Number()`/`String()` 强转、ASCII token 正则、宽松 base64url JWT `exp`、`epochMs`、cookie 到期取小）；`readLogin` 域矩阵；`seedSiteCookie` 的 JSON / 值 / 过期辅助；9 个单元测试（含全部 26 条冻结向量）。 |
| `src/cookie.rs` | 固定 store UUID A/B；`WKWebsiteDataStore.dataStoreForIdentifier:`；`getAllCookies` / `setCookie` / `deleteCookie` / `fetchDataRecords` + `removeData`；`delete_cookie_named_sync`（`WKHTTPCookieStore.deleteCookie` 单项删除，用于 removed-cookie 运行时测试）；主线程派发并在 completion block 内持有 store；`inject_site_cookie_sync`（`.nio.cn`、`/`、Secure、SameSite=Lax、`floor(expiresAt/1000)` 或 now+604800）；`clear_store_sync`（先 `deleteCookie` → `removeData` → 8 次空读验证并删除回魂 cookie）。 |
| `src/login.rs` | `login-a` / `login-b` 窗口（1200×825、`profile_identifier`、`background_throttling(Disabled)`、`on_navigation`、`on_new_window → Deny`、`on_download → false`、`on_permission_request → Deny`、`on_page_load`）；`LoginConfig::visible_and_focused()`（`show && !hidden`，单测）；生产导航守卫 `https` + `(^\|\.)nio\.(cn\|com)$`；合成 loopback 测试 origin 覆盖；250 ms `getAllCookies` 轮询控制器；交互 5 分钟 / 隐藏 30 秒 deadline；8 秒 settle 读取；捕获即关闭；取消 / 关闭路由；`classify_renewal`（rotated/extended/unchanged/missing，镜像 Electron `NioSession.refresh` 谓词；`LoginOutcome.renewal_change`）；debug-only `POC_OPEN_DEVTOOLS=1` 钩子（仅可见交互窗口，`devtools_hook_requested` 门控）与 round-4 debug-only `POC_HOLD_OPEN=1` 保持窗口打开钩子（仅可见交互窗口，`hold_open_requested` = `show && !hidden && env == "1"`，release 编译期移除；捕获后保持窗口与 Inspector 打开直至手动关闭，手动关闭以 `cookie-change` ok=true 完成）；7 个单元测试（含 `hold_open_gate_only_visible_interactive_and_env_one`）。 |
| `src/webview_util.rs` | 原生侧 `evaluateJavaScript`（NSString/NSNumber 处理）与异步 IIFE 探针；`webview_config_probe`（`WKPreferences.inactiveSchedulingPolicy`、`drawsBackground` KVC、`WKUserContentController.userScripts` 计数、`WKWebView.isInspectable`）；强化 `NO_IPC_PROBE_BODY`（`no_preload_globals`、`window.webkit` 探针、debug/release ACL 拒绝文案）。未使用 Electron 标志的 KVC override 探针（WKWebView 无 `contextIsolation`/`nodeIntegration` 键，对应性通过运行时缺失的 preload/Node globals 与 app message handlers 记录）。 |
| `src/state.rs` | 共享状态：当前/最近/历史登录结果、仅内存保存的完整 token（从不序列化）、cookie 脱敏（`nio-account-info` → 长度 + sha256 前缀；`RedactedLogin` 4 字符前缀 + 长度）、`LoginOutcome.renewal_change`；`ActiveLogin.hold_open` / `capture_held`（round 4，serde default）；`app_identity_paths()`（只读解析 identifier 与 `app_data_dir`/`app_local_data_dir`/`app_config_dir`/`app_cache_dir`/`app_log_dir` 及 WKWebView store 根存在性；`get_status.app.identity_paths`）；状态快照（`app.capabilities` / `login_windows_in_capabilities` 由配置派生）、origin 报告与 condvar 等待。 |
| `src/capability.rs`（整改新增） | 编译期嵌入 `capabilities/app.json` / `capabilities/local-custom.json`；`url_pattern_matches`、`summary_lines`、`login_windows_in_capabilities`；供 `origin-http` / `origin-custom` / `tray` / `ui-commands` / status 的配置派生检查使用（替代硬编码 `true` / 字符串）。 |
| `src/commands.rs` | Tauri 命令：`ping`、`report_origin_test`、`get_status`、`login_start`、`login_cancel`、`inject_token`、`clear_store`；主窗口（`http://127.0.0.1:<port>/`）、自定义协议窗口（`tauri://localhost`）、交互启动。 |
| `src/server.rs` | `std::net::TcpListener` 本地服务器，127.0.0.1:17659（被占用或 `POC_FORCE_PORT_FALLBACK=1` 时回退随机端口）；路由 `/`、`/api/ping`、`/api/echo-cookie`、`/login-set`、`/login-plain`、`/persist-set`、`/set-store-a`、`/set-store-b`（写入 localStorage + IndexedDB `poc_idb` + CacheStorage 标记）、`/read-storage`（回读 localStorage/document.cookie/IndexedDB/CacheStorage）、`/blocked`、`/redirect-evil`、`/redirect-local`、`/download`、`/favicon.ico`、`/panel.html`、`/api/panel`。 |
| `src/control_ui.html` | 控制 UI：origin 自测、Login A/B、Renew A/B（隐藏）、Inject test token、Clear A/B、Refresh status、Cancel active；cookie 表（脱敏）、捕获日志、诊断计数、app 信息、请求日志；每秒轮询 `get_status`（仅此 1 s `setInterval`，**无自动续期调度器**）；active-login 行在 `POC_HOLD_OPEN=1` 时显示 `hold-open (debug POC_HOLD_OPEN=1): window will stay open after cookie capture` / `cookie captured — close window to finalize`。 |
| `src/tray.rs` | 18×18 代码生成模板托盘图标（“N” 单色）、tooltip `NIO Mate`、标题 `蔚来`、右键菜单（`Show/Hide Panel` + 分隔符 + `Quit`）、左键 toggle；`panel` 窗口（342×470、无边框透明、`NSPopUpMenuWindowLevel`=101、collectionBehavior=321、无阴影、不可移动）；`window-vibrancy` Popover / FollowsWindowActiveState / radius 12；按显示器 work area 的 Electron 定位公式；`PanelController` 350 ms 防抖；运行时原生内省 `NativeWindowState` / `read_window_state` / `inspect_focus_state` / `inspect_app_activation` / `activate_app`（level、collectionBehavior、styleMask、isOpaque、backgroundColor alpha、hasShadow、movable、visible/key/main、keyWindow/mainWindow、NSApp.isActive；`activate_app` 仅用于 login-lifecycle 的 active-app 隐藏续期基线）；11 个单元测试。 |
| `src/panel.html` | 面板 UI（`/panel.html`）：标题 `NIO Mate`、状态 pill、4 行（账号/车辆/续航/轮询，来自 `GET /api/panel` 合成数据）、footer 显示 origin 与 `IPC pong`；透明背景 + 12 px 圆角卡片。 |
| `src/autotest.rs` | `POC_AUTOTEST` 模式：`cookie-js-http`（26 项，含 `login_webview_is_inspectable_matches_build`）、`cookie-persist-set`（真实 SIGKILL；kill 后阻塞直至 SIGKILL 送达，无 abort 回退）/ `cookie-persist-verify`、`cookie-clear`（14 项，含 localStorage+IndexedDB+CacheStorage 标记/清除/回读与 store B 存储完好）、`cookie-rotation`（7 项）、`cookie-inject`（9 项）、`origin-http`（9 项，配置派生 capability 检查）、`origin-custom`（5 项）、`nio-probe`（2 项），以及 `login-capture`（12 项，含可见登录窗口运行时内省、Electron webPreferences 对应、removed-cookie、preload globals）、`login-lifecycle`（10 项，含 rotated/extended/unchanged 分类、隐藏窗口不可见/焦点、active-app 无抢焦点与 `background_throttling` 断言）、`ui-commands`（10 项，含 `identity_paths_resolved_readonly`）、`tray`（28 项，含运行时 `window_options` 内省）；round-4 新增定向模式 `hold-open-check`（不在 `run-autotests.sh` 套件内，debug 6 项 / release 3 项，验证 `POC_HOLD_OPEN=1` 门控、保持窗口、手动关闭完成与 release 编译期移除）。单行 JSON 输出到 stdout，可选写证据文件，exit 0/1（持久化 set 为 SIGKILL → 137）。 |
| `src/main.rs` / `src/account.rs` / `src/util.rs` | 应用装配、窗口事件路由、autotest 防自动退出、分区选择规则（单测）、脱敏、ISO-8601 UTC。 |
| `build.rs` / `permissions/default.toml` / `capabilities/*.json` / `tauri.conf.json` / `dist/*` / `icons/*` | 应用 ACL manifest（`allow-*` 自动生成）；`capabilities/app.json` 为 `main`+`panel` 授予 remote `http://127.0.0.1:*`（`local:false`）；`capabilities/local-custom.json` 为 `custom` 授予 local；嵌入的 custom-protocol 资源；RGBA 图标；最低 macOS 14.0。 |
| `scripts/run-autotests.sh` | 构建 + `cargo test` + 全部模式 → `evidence/`、`evidence/logs/` 与 `evidence/verification/logs/exit-<tag>.txt`（每次运行写退出码），摘要写 `evidence/autotest-summary.txt`（由 `scripts/summarize-evidence.py` 按 ok/total 计数重新生成；round 4 起该脚本在构建日志带 `/usr/bin/time -p` 尾部时仍显示 cargo `Finished` 行）。 |
| `sidecar/` | 预算测量脚本（`measure.sh`、`launch-test.mjs`、`resign.sh`、`check-plain-node.mjs`、`collect.py`、`test-page.html`），**仅测量用途**，不含 `BrowserLoginProvider`。 |
| `README.md` / `notes/*` / `evidence/*` | 构建与交互步骤、scout 指南、规格、构建报告、预算报告与证据；`docs/adr/0008`–`0013` 为新增 Proposed ADR 草案（见 §4 决策行与 §9）。 |

**明确未实现（按 POC 范围 / 延后）**：自动续期调度器（`NioSession` 60 s 循环、fetch log `蔚来官网已更新会话`、账号级状态文案 `官网暂未签发新凭据` / `官网会话需要重新登录`）；账号轮换事务（`interacting` 锁、`beforeSwitch`、staged commit、失败回滚）；原生短信/密码登录网关（`requestLoginCode` / `loginWithSms` / `loginWithPassword` / 密码 pepper + SHA3-256 + hybrid OAEP）与 `login-device.json` / 临时 `mystery-box` 分区 Black-Box 获取；会话文件加解密；`window.nioAccount` / `window.nioTray` 同步 shim 与完整 `nio:account` / `nio:tray` 动作；完整 7 项托盘菜单、30 秒托盘刷新、面板动作与 `resize` IPC、`/api/tray`；通知 / 窗口状态 / 菜单快捷键 / 自启 / 单实例 / 外部链接 / Electron userData 迁移（F1–F8，延后至 Phase 5）；`.app` 打包、签名与公证（ADR 0011/0012 仅草案，未实现）。

**固定标识**：Store A = `79792360-8720-5926-ae16-02009e82ee7a`（UUIDv5(NAMESPACE_DNS, `nio-mate.account`)）；Store B = `2b95be6d-e324-5849-a95d-f0608c4c837b`（UUIDv5(NAMESPACE_DNS, `nio-mate.alternate`)）。未打包二进制的 store 路径为 `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<uuid>/`（按可执行文件名，不是 identifier；ADR 0012）。

---

## 3. 精确命令（Build / Run / Autotest）

以下命令与 `results.json.commands`（42 条）一致。round-4 重建后在当前二进制上刷新了 `cookie-js-http`、`login-capture`、`login-lifecycle`、`ui-commands`、3 项 release 冒烟、`devtools-hook-check`，并新增 `hold-open-check`（debug/release）、`login-lifecycle`（`POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1`）与忙端口回退 `origin-http`；`cookie-clear`、`cookie-rotation`、`cookie-inject`、6 组持久化、`origin-http` 首选 17659 / forced 62604、`origin-custom`、`tray`、`nio-probe`、交互冒烟与 TLS 基线保留 round-3 日志（保留模式代码路径与核心模块 round-4 未改动；round 4 改动了 src/autotest.rs 新增 hold-open-check、src/login.rs 的 POC_HOLD_OPEN 门控、src/state.rs 与 src/control_ui.html；时间戳早于 round-4 二进制）。当前构建/测试日志为 `evidence/cargo-*.log`（完整输出含 cargo `Finished` 计时）；`evidence/verification/logs/environment.log`、`cargo-test.log` / `cargo-build.log` / `cargo-release-build.log`、`evidence/verification/commands-autotest.tsv`、`commands-autotest-extra.tsv`、`commands-release.tsv`、`commands-targeted-round4.tsv`、`evidence/autotest-summary.txt`、`exit-*.txt` 均由当前证据生成。

### 3.1 构建与单元测试

```bash
cd /Users/kale/NIO-Mate-poc/poc/tauri-poc

cargo test
# test result: ok. 35 passed; 0 failed; 0 ignored; real 3.63s
# 含 fixture_parse_web_login_all_vectors（26 条 fixtures/session/vectors.json）、capability 通配符/URL 匹配、login::tests::classify_renewal_matches_nio_session_refresh_predicates、login::tests::hold_open_gate_only_visible_interactive_and_env_one、interactive_visible_and_hidden_renewal_never_visible（含 POC_OPEN_DEVTOOLS 门控）、边界/域/导航/托盘单元测试
# 日志：evidence/cargo-test.log（当前；evidence/verification/logs/cargo-test.log 为同一文件的副本）

cargo build
# Finished `dev` profile [unoptimized] target(s) in 5.32s（/usr/bin/time -p: real 5.36s, user 5.49s, sys 0.56s；0 warnings）
# debug 二进制 33,378,512 bytes（mtime 2026-12-24T21:13:40Z / 本地 2026-12-25 05:13:40）
# 日志：evidence/cargo-build.log（完整构建输出）

cargo build --release --features custom-protocol
# Finished `release` profile [optimized] target(s) in 14.66s（/usr/bin/time -p: real 14.68s, user 60.40s, sys 1.26s；0 warnings）
# release 二进制 13,977,328 bytes（mtime 2026-12-24T21:13:55Z / 本地 2026-12-25 05:13:55）
# 日志：evidence/cargo-release-build.log（完整构建输出）
```

### 3.2 自动测试模式（单条）

```bash
# 通用形式（POC_AUTOTEST=<mode>；证据写 evidence/<mode>.json，stdout 单行 JSON）
POC_AUTOTEST=cookie-js-http POC_EVIDENCE_DIR="$PWD/evidence" ./target/debug/nio-mate-tauri-poc
```

全量脚本：

```bash
./scripts/run-autotests.sh
# 可选环境变量：POC_SKIP_BUILD=1、POC_SKIP_NIO_PROBE=1、POC_SKIP_TRAY=1、POC_FORCE_PORT_FALLBACK=1
# 摘要：evidence/autotest-summary.txt（由 scripts/summarize-evidence.py 从当前 evidence/logs 生成；每项列出 ok/total 检查数与退出码；round-4 定向运行另行附加）
```

验证时实际执行的关键调用（完整清单见 `results.json.commands`；逐次 stdout/stderr 见 `evidence/logs/` 与 `evidence/verification/logs/`）：

```bash
# round-4 在当前二进制上刷新
POC_AUTOTEST=cookie-js-http   ./target/debug/nio-mate-tauri-poc   # 26/26 checks, 8746 ms (port 17659)
POC_AUTOTEST=login-capture    ./target/debug/nio-mate-tauri-poc   # 12/12 checks, 9936 ms (port 17659; auto-close 56.6 ms)
POC_AUTOTEST=login-lifecycle  ./target/debug/nio-mate-tauri-poc   # 10/10 checks, 56927 ms (port 17659)
POC_AUTOTEST=ui-commands      ./target/debug/nio-mate-tauri-poc   # 10/10 checks, 4228 ms (port 17659)
POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=login-capture ./target/debug/nio-mate-tauri-poc  # 12/12, 5649 ms, devtools_open=true, window_closed=true
POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=hold-open-check ./target/debug/nio-mate-tauri-poc   # 6/6, 6788 ms, hold_open=true, capture_held 60.0 ms, manual close 62.4 ms
POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=hold-open-check ./target/release/nio-mate-tauri-poc  # 3/3, 9482 ms, compiled out, auto-close 62.2 ms
POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=login-lifecycle ./target/debug/nio-mate-tauri-poc     # 10/10, 57284 ms, hidden renewal unaffected
# 忙端口回退：先以 dummy TCP listener 占用 127.0.0.1:17659（PID 50051），再取消 POC_FORCE_PORT_FALLBACK
env -u POC_FORCE_PORT_FALLBACK -u POC_HOLD_OPEN -u POC_OPEN_DEVTOOLS POC_AUTOTEST=origin-http ./target/debug/nio-mate-tauri-poc   # 9/9, 210 ms, random port 63737, used_preferred=false, forced_fallback_env=null
# round-3 保留（保留模式代码路径与核心模块 round-4 未改动；round 4 改动了 autotest.rs/login.rs/state.rs/control_ui.html）
POC_AUTOTEST=cookie-clear     ./target/debug/nio-mate-tauri-poc   # 14/14 checks, 9932 ms (port 17659)
POC_AUTOTEST=cookie-rotation  ./target/debug/nio-mate-tauri-poc   # 7/7 checks, 9565 ms (port 17659)
POC_AUTOTEST=cookie-inject    ./target/debug/nio-mate-tauri-poc   # 9/9 checks, 10596 ms
POC_AUTOTEST=cookie-persist-set POC_PERSIST_EXIT_DELAY_MS=0    ./target/debug/nio-mate-tauri-poc   # run1 2/2, exit 137 (SIGKILL)
POC_AUTOTEST=cookie-persist-verify                             ./target/debug/nio-mate-tauri-poc   # run1 4/4
POC_AUTOTEST=cookie-persist-set POC_PERSIST_EXIT_DELAY_MS=0    ./target/debug/nio-mate-tauri-poc   # run2 2/2, exit 137
POC_AUTOTEST=cookie-persist-verify                             ./target/debug/nio-mate-tauri-poc   # run2 4/4
POC_AUTOTEST=cookie-persist-set POC_PERSIST_EXIT_DELAY_MS=200  ./target/debug/nio-mate-tauri-poc   # run3 2/2, exit 137
POC_AUTOTEST=cookie-persist-verify                             ./target/debug/nio-mate-tauri-poc   # run3 4/4
POC_AUTOTEST=cookie-persist-set POC_PERSIST_EXIT_DELAY_MS=100  ./target/debug/nio-mate-tauri-poc   # delay100 2/2, exit 137
POC_AUTOTEST=cookie-persist-verify                             ./target/debug/nio-mate-tauri-poc   # delay100 4/4
POC_AUTOTEST=cookie-persist-set POC_PERSIST_EXIT_DELAY_MS=500  ./target/debug/nio-mate-tauri-poc   # delay500 2/2, exit 137
POC_AUTOTEST=cookie-persist-verify                             ./target/debug/nio-mate-tauri-poc   # delay500 4/4
POC_AUTOTEST=cookie-persist-set POC_PERSIST_EXIT_DELAY_MS=2000 ./target/debug/nio-mate-tauri-poc   # delay2000 2/2, exit 137
POC_AUTOTEST=cookie-persist-verify                             ./target/debug/nio-mate-tauri-poc   # delay2000 4/4
POC_AUTOTEST=origin-http      ./target/debug/nio-mate-tauri-poc   # 9/9 checks, 209 ms（preferred port 17659, used_preferred=true）
POC_AUTOTEST=origin-http POC_FORCE_PORT_FALLBACK=1 ./target/debug/nio-mate-tauri-poc   # 9/9, 232 ms（port 62604）
POC_AUTOTEST=origin-custom    ./target/debug/nio-mate-tauri-poc   # 5/5 checks, 215 ms
POC_AUTOTEST=tray POC_TRAY_SCREENSHOT=evidence/tray-panel-autotest.png ./target/debug/nio-mate-tauri-poc  # 28/28, 3189 ms (port 17659)
POC_AUTOTEST=nio-probe        ./target/debug/nio-mate-tauri-poc   # 2/2 checks, 20349 ms, status=LOADED（207 resources / 18 domains）
```

Release 二进制冒烟（`is_dev=false`，round-4 刷新）：

```bash
POC_AUTOTEST=origin-http   ./target/release/nio-mate-tauri-poc   # 9/9, 214 ms
POC_AUTOTEST=origin-custom ./target/release/nio-mate-tauri-poc   # 5/5, 199 ms
POC_AUTOTEST=cookie-js-http ./target/release/nio-mate-tauri-poc  # 26/26, 8698 ms（ACL 拒绝文案 'Command ping not allowed by ACL'；is_inspectable=false）
```

### 3.3 交互模式与冒烟

```bash
# 交互模式：启动本地服务器（17659 被占用时随机回退端口）并打开主窗口控制 UI
./target/debug/nio-mate-tauri-poc
# 冒烟结果（evidence/verification/logs/interactive-smoke.log；round-3 保留 2026-12-24T17:35:51Z）：
#   port 17659（used_preferred=true）；tray+panel ready（level 101, behavior 321, vibrancy Popover）
#   GET / → 200 (21638 B)；/panel.html → 200 (5007 B)；/api/panel → 200 (364 B)；/api/ping → 200 (122 B)
#   进程以 SIGTERM 结束（exit 143），无残留进程
```

### 3.4 Sidecar 预算重测

```bash
POC_SIDECAR_EVIDENCE=evidence/verification/sidecar-budget-rerun.json ./sidecar/measure.sh
# exit 0（整改前重测，sidecar 未改动）；复现原始测量：full 684.11 MB / 297.19 MB zip（FAIL 600/250）；
# chromium-only 484.49 MB / 206.63 MB（PASS）；idle RSS 903.87 MB vs 300 MB FAIL；
# 8 种 launch 模式；ad-hoc 嵌套签名 13 项 verify rc 0 / spctl rc 3 / hardened-runtime launch FAIL；
# 公证未测（tested=false, status=UNKNOWN）；真实 NIO 验收未测（验收行 S4 已按 FAIL 记录：无 sidecar provider）
# raw JSON acceptance 字段已标注为 S4 FAIL（acceptance_annotation 保留脚本原始 PENDING_USER 值；原始测量未改动）
# 日志：evidence/verification/logs/sidecar-measure-rerun.log；JSON：evidence/verification/sidecar-budget-rerun.json
```

---

## 4. PASS / FAIL / PENDING_USER / BLOCKED 矩阵（Phase 2 验证组 G1–G8 + 决策行 D1/D2/D4/D5）

**状态定义**（与 `results.json.matrix` 一致）：

- **PASS**：对应验收条件已由已执行证据满足。
- **FAIL**：未满足验收条件，包括“部分验证但完整验收未达成”、POC 范围外/未实现项，以及延后项（F1–F8 为 FAIL，证据以 `DEFERRED:` 标注处置与理由，不计为 PASS）。
- **PENDING_USER**：需要真实 NIO 账号或人工交互/视觉确认才能关闭、且相关功能已实现的行（真实登录、短信、密码、验证码、Black-Box 服务端接受度、真实隐藏续期、真实 token 登录、重启持久化、T2 全屏 Space 视觉确认、D1 决策）。
- **BLOCKED**：因环境/网络等外部阻塞无法执行。本矩阵 **0 行 BLOCKED**（`nio-probe` 到达 `https://www.nio.cn/`，`status: LOADED`）。

**组映射（如实对应计划结构）**：`G1–G8` 对应迁移计划 §5 Phase 2 的 8 个验证项（计划原文“完整 8 组验证”），并与 `notes/desktop-spec.md` §8 的行组一致。迁移计划 §7.3 只有 **6 个编号闸门项**和 1 段回退条款；G5–G8 **不是** §7.3 项 5–8。覆盖关系如下：

| 组 | 主题（行） | 计划 §5 Phase 2 验证项 | 计划 §7.3 覆盖 |
|---|---|---|---|
| G1 | Cookie / data store（L1–L9） | 项 1 | 项 1（独立 data store、HttpOnly 枚举、`parseWebLogin`、最低 macOS/API）；重启可读与 rotated/extended/unchanged 交叉引用 G4 的 R1/L7/R6 |
| G2 | 官网加载与 WebKit 兼容（P1–P6） | 项 2 | 项 2（WebKit 引擎与 Chrome UA 差异实测）与项 6（第三方域、导航/popup 策略；P2/P6） |
| G3 | 认证与 Black-Box（A1–A7） | 项 3 | 项 2（短信/密码/网易验证码/同盾 Black-Box 服务端接受度）与项 5（原生短信/密码网关 A5–A7） |
| G4 | 持久化、轮换、续期、事务、token 注入（R1–R10） | 项 4 | 项 1（重启可读、rotated/extended/unchanged）、项 3（两账号轮换、清空单分区、失败不破坏旧账号、立即退出持久化）、项 4（官网隐藏续期跨日稳定、隐藏 BrowserWindow 语义）、项 5（`SavedLogin.token` 注入 R9） |
| G5 | Chromium sidecar 回退（S1–S6） | 项 5 | §7.3 列表后的回退条款（“失败即采用 Chromium sidecar；同时在 Phase 2 验证 sidecar 打包/签名/体积预算”），**不是** §7.3 编号项 5 |
| G6 | 托盘与面板（T1–T12） | 项 6 | 不在 §7.3；desktop-spec §8 G6 / 计划 §5 Phase 2 项 6 |
| G7 | Origin 与 IPC（O1–O8） | 项 7 | 不在 §7.3 编号项中；O7 的登录组件导航/popup/下载/权限部分对应 §7.3 项 6；其余为计划 §5 Phase 2 项 7 |
| G8 | 延后的桌面等价项（F1–F8） | 项 8（可后置，见 Phase 5） | 不在 §7.3；desktop-spec §8 G8 / §9；F1 另见计划 §7.1 已知缺口说明 |
| D1/D2/D4/D5 | 决策行 | 计划 §5 Phase 2 出口（决策 ADR：登录、sidecar 预算、origin、打包/签名/平台）与 §13 | 不适用 |

**计数**：PASS 13 · PENDING_USER 15 · FAIL 42 · BLOCKED 0（总计 70 行；由 `evidence/results.json.matrix` 计算）。

### G1 — Cookie / data store（L1–L9）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| L1 | 登录 WebView 使用隔离的非默认 `WKWebsiteDataStore`；窗口 1200×825，续期隐藏 / 登录可见，无 preload，sandbox/contextIsolation，`backgroundThrottling` false。 | **PASS** | PASS — runtime introspection (visible + hidden login windows) + store isolation + preload/Node absence: login-capture exit 0 (12/12): login_window_visible_introspected — visible interactive login window (LoginConfig::interactive(..., show=true), the production login_start builder path): NSWindow frame 1200x825, title '蔚来官网登录 · www.nio.cn', style_mask_raw=32783 Titled\|Closable\|Miniaturizable\|Resizable\|FullSizeContentView, window_visible=true, window_is_key=true, window_is_main=true, app_is_active=true, is_opaque=true, background_color_alpha=1.0; WKWebView inactive_scheduling_policy_raw=2 (None) = background_throttling(Disabled), is_inspectable=true (debug build), user_scripts_count=9 Tauri/wry bootstrap scripts (POC adds none), devtools_open=false without POC_OPEN_DEVTOOLS; hidden login_window_options_introspected (window_visible=false); no_preload_globals (require/process/module/exports/Buffer/__dirname/__filename undefined); electron_webpreferences_equivalence (window.webkit.messageHandlers=[] — no app handlers; WKWebView has no Electron contextIsolation/nodeIntegration KVC keys, so the sandbox/nodeIntegration:false/contextIsolation equivalence is evidenced by absent preload/Node globals and zero app message handlers); cookie-js-http exit 0 (26/26: store A UUID 79792360-8720-5926-ae16-02009e82ee7a; store_b_isolated/default_store_isolated true; no_ipc_shims_absent; no_preload_globals; login_webview_is_inspectable_matches_build debug true); cookie-clear exit 0 (14/14: localStorage+IndexedDB+CacheStorage markers set in A/B, A cleared, B intact, default untouched); login-lifecycle exit 0 (10/10: hidden=true renewal; hidden window not visible/focused; inactive_scheduling_policy_raw=2; active-app hidden renewal no focus steal). Sources: evidence/logs/login-capture.stdout.json, cookie-js-http.stdout.json, cookie-clear.stdout.json, login-lifecycle.stdout.json, evidence/cargo-test.log. |
| L2 | 通过 `WKHTTPCookieStore.getAllCookies` 枚举 HttpOnly cookie 的全部字段；真实 `nio-account-info` 枚举并解析。 | **PENDING_USER** | Synthetic part PASS: cookie-js-http exit 0 (26/26: HttpOnly/Secure/SameSite=Strict/session/JS cookies enumerated with all fields, js_readback_hides_httponly, httponly_sent_to_server, no_preload_globals); cookie-inject exit 0 (9/9: synthetic nio-account-info .nio.cn enumerated and parseWebLogin round-trip). Live part PENDING_USER: real nio-account-info enumeration/parse requires a real NIO login (user-executable per REPORT §6.4). Sources: evidence/logs/cookie-js-http.stdout.json, cookie-inject.stdout.json. |
| L3 | Rust `parseWebLogin` 匹配 `fixtures/session/vectors.json` 全部 26 条冻结向量与边界。 | **PASS** | PASS — cargo test exit 0: 35 passed, 0 failed; fixture_parse_web_login_all_vectors loads fixtures/session/vectors.json and asserts all 26 parseWebLogin cases; token_length_and_padding_boundaries, expiry_boundaries_and_number_coercion, jwt_lenient_decode_and_parts, uri_decode_semantics, nullish_and_string_coercion, js_number_formatting, capability, login (classify_renewal, hold_open_gate_only_visible_interactive_and_env_one, devtools gate) and tray tests pass. Sources: evidence/cargo-test.log (identical copy at evidence/verification/logs/cargo-test.log). |
| L4 | 记录 `WKWebsiteDataStore(forIdentifier:)` 最低 macOS、Tauri/wry 版本、API 路径；低于最低版本有明确错误/回退。 | **FAIL** | FAIL (partial) — metadata recorded: macOS 27.0 (26A428) arm64, tauri 2.13.1, wry 0.58.2; platform metadata data_store_api='WKWebsiteDataStore.dataStoreForIdentifier: (wry profile_identifier)', min_macos_for_data_store='14.0'; tauri.conf.json minimumSystemVersion=14.0. Unmet acceptance clauses: (1) not built/run on the recorded minimum OS (macOS 14.0) — only macOS 27.0 executed; (2) below-minimum error/fallback (macos_major_version()<14 guard) is code-inspected only and cannot be executed on this macOS 27 host. Sources: evidence/logs/cookie-js-http.stdout.json (platform), evidence/logs/ui-commands.stdout.json, evidence/verification/logs/environment.log (refreshed 2026-12-25T00:28:07Z), src/login.rs. |
| L5 | 两个固定 store UUID（account / alternate），不随启动重新生成。 | **PASS** | PASS — cargo test exit 0 (35 passed): fixed_store_identifiers_are_frozen asserts A=79792360-8720-5926-ae16-02009e82ee7a, B=2b95be6d-e324-5849-a95d-f0608c4c837b; cookie-js-http exit 0 (26/26: store_uuid=A; cookies_a present, cookies_b/cookies_default empty); cookie-clear exit 0 (14/14: B cookies + localStorage/IndexedDB/CacheStorage intact after clearing A); cookie-rotation (7/7) and cookie-inject (9/9) reuse the same UUIDs across processes. Sources: evidence/cargo-test.log, evidence/logs/cookie-js-http.stdout.json, cookie-clear.stdout.json, cookie-rotation.stdout.json, cookie-inject.stdout.json. |
| L6 | JS cookie 与 HttpOnly cookie 区分与捕获；忽略 removed cookie；`readLogin` 名称/域/过期/未变更过滤精确。 | **FAIL** | FAIL (partial) — runtime clauses verified: cookie-js-http exit 0 (26/26: document.cookie shows JS/secure cookies but hides HttpOnly (js_readback_hides_httponly), HttpOnly enumerated with all fields, server echo shows HttpOnly sent); login-capture exit 0 (12/12: removed_cookie_ignored_no_capture — nio-account-info injected and enumerated, deleted externally via WKHTTPCookieStore.deleteCookie (deleted_count=1, delete_call_ms=30.1), absent before launch and during 1200 ms polling, window stays open, no outcome/history/saved login; live cookie then captured on cookie-change at 56.6 ms; window_closed=true); cargo test exit 0 (35 passed: read_login_domain_matrix, qualifying_login_filters_expiry_and_unchanged, login empty-snapshot never qualifies). Unmet clause: observation is a 250 ms polling snapshot diff, not WKHTTPCookieStoreObserver; removed cookies are not reported as removed events (only ignored because absent from snapshots). Sources: evidence/logs/cookie-js-http.stdout.json, login-capture.stdout.json, evidence/cargo-test.log. |
| L7 | Cookie 变更观察捕获页面加载后的异步更新（隐藏续期），含 set 与 removed；真实站点异步续期。 | **PENDING_USER** | Automated part PASS: login-lifecycle exit 0 (10/10): hidden renewal (hidden=true) rotation captured via cookie-change (inject->capture 89.8 ms; outcome elapsed 2106.2 ms includes ~1.2 s hidden-window introspection/timer before injection; renewal_change=rotated); extended expiry (same token, later expiry) captured via cookie-change (inject->capture 198.8 ms; elapsed 784.4 ms; renewal_change=extended); unchanged cookie returned at 8161.9 ms settle (method=settle; renewal_change=unchanged); hidden_renewal_window_not_visible_or_focused (window_visible=false, is_key=false, is_main=false, app inactive before/during, no key/main window); hidden_renewal_active_app_no_focus_steal (visible main window + NSApplication.activate: app_is_active=true before/during, key/main window stayed main, hidden window never visible/key/main); hidden_renewal_background_throttling_disabled (inactive_scheduling_policy_raw=2 None; 50 ms timer ticks=7 at [53,104,155,207,259,310,1139] ms, 250 ms ticks=4 in 1206.4 ms; cadence not full-rate, recorded); removed cookie ignored (login-capture removed_cookie_ignored_no_capture). Round-4 refreshed login-lifecycle log; login-lifecycle with POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1 also 10/10 (hidden renewal unaffected). Live part PENDING_USER: real-site async renewal on www.nio.cn not exercised (user-executable per REPORT §6.6; nio-probe rerun still saw no on_page_load Finished within 20 s, so real hidden renewal may end in timeout). Caveat: 250 ms polling snapshot diff, not WKHTTPCookieStoreObserver. Sources: evidence/logs/login-lifecycle.stdout.json, login-capture.stdout.json, nio-probe.stdout.json. |
| L8 | `readLogin` 精确域规则：去掉一个前导 `.`；仅接受 `nio.cn`/`www.nio.cn`；cookie URL `https://www.nio.cn/`；`expiry <= now` 拒绝。 | **PASS** | PASS — cargo test exit 0 (35 passed): read_login_domain_matrix accepts nio.cn/.nio.cn/www.nio.cn/.www.nio.cn and rejects app.nio.cn/nio.com/.nio.com/evil.nio.cn/nio.cn.evil.com/empty/..nio.cn/www.nio.cn.; rejects wrong name; fixture vectors + qualifying_login_filters_expiry_and_unchanged confirm expiry<=now rejected and cookie expiry rules. Source: evidence/cargo-test.log. |
| L9 | Cookie 值端到端往返：`encodeURIComponent(JSON)` → 枚举 → `parseWebLogin` → token/expiresAt/userId；保留 JWT `exp` 与 cookie 到期取小。 | **PASS** | PASS — cargo test exit 0 (35 passed): fixture vectors (26 cases: encoded/raw JSON/JWT/expiry variants), jwt_lenient_decode_and_parts, seed_cookie_round_trip (seed JSON exact, default now+604800s, parse round-trip), expiry_boundaries_and_number_coercion; cookie-inject exit 0 (9/9): encodeURIComponent(JSON.stringify(...)) seed value enumerated, decoded JSON exact key order/content, parseWebLogin round-trip. Sources: evidence/cargo-test.log, evidence/logs/cookie-inject.stdout.json. |

### G2 — 官网加载与 WebKit 兼容（P1–P6）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| P1 | 真实 `https://www.nio.cn/` 加载且登录组件在 WKWebView 中渲染；截图、网络日志、登录表单可见、无致命 JS 错误。 | **PENDING_USER** | PENDING_USER: requires real NIO account/interactive login. nio-probe exit 0 status LOADED on https://www.nio.cn/ (title NIO蔚来汽车官方网站, body text 1834 chars, 207 resources; didFinishNavigation did not fire within 20 s, readyState interactive), but login form visibility/screenshot/JS errors were not exercised. User-executable per REPORT §6.2-§6.4. Source: evidence/logs/nio-probe.stdout.json. |
| P2 | 所需第三方域加载（`www.nio.cn`、`app.nio.com`、`gateway-front-external.nio.com`、`palm.nio.com`、`cstaticdun.126.net` 等）；完整域名清单；无必需资源被阻断；ATS allowlist。 | **PENDING_USER** | PENDING_USER: complete domain inventory and no-required-resource-blocked/ATS allowlist require live interactive login (REPORT §6.4). nio-probe exit 0 recorded 18 resource domains incl. www.nio.cn, gateway-front-external.nio.com, palm.nio.com, cstaticdun.126.net, c.dun.163.com, ir-sdk.dun.163.com, necaptcha.nosdn.127.net, sensors.nio.com, cdn-public(-stg).nio.com, baidu/hotjar hosts. Source: evidence/logs/nio-probe.stdout.json (resource_domains). |
| P3 | WebKit 引擎与 Chrome UA / fingerprint / UA-CH 差异不致服务端拒绝；记录 UA 覆盖与缺失 UA-CH；登录请求被接受或明确 PASS/FAIL 与服务端响应证据。 | **PENDING_USER** | PENDING_USER: server acceptance requires real login (REPORT §6.4). nio-probe exit 0 recorded WKWebView UA 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)'; missing UA-CH documented; login request acceptance not tested. Sources: evidence/logs/nio-probe.stdout.json, evidence/logs/cookie-js-http.stdout.json (echoCookie.user_agent). |
| P4 | 登录组件 JS / CSP / iframe / storage 在 WKWebView 中兼容；无 unsupported-API 控制台错误；验证码/iframe/storage 流程可用；CSP 不阻断必需资源。 | **PENDING_USER** | PENDING_USER: login component JS/CSP/iframe/storage compatibility requires interactive login (REPORT §6.2/§6.4). nio-probe exit 0 observed NetEase captcha scripts/jpg and Tongdun palm fm.js/profile.json load in WKWebView, but captcha/iframe/storage flows and console errors were not completed. Source: evidence/logs/nio-probe.stdout.json (captcha_or_blackbox_scripts, page_diagnostics). |
| P5 | NIO 与第三方主机的 TLS/ATS/证书处理；所有必需主机完成 TLS 且无证书错误/弹窗；记录 ATS 配置。 | **PENDING_USER** | PENDING_USER: prompt-free TLS/ATS across all required hosts during live login requires an interactive session (REPORT §6.3/§6.4). nio-probe exit 0 loaded https://www.nio.cn/ and subresources in WKWebView; no explicit certificate/ATS check or login-host matrix. Source: evidence/logs/nio-probe.stdout.json. |
| P6 | 顶层导航守卫精确：仅 `https:` + 主机 `/(^\|\.)nio\.(cn\|com)$/`；检查重定向；拒绝弹窗。 | **PASS** | PASS — cargo test exit 0 (35 passed): production_nav_guard_matches_electron_examples (allowed https www/app/gateway/palm/foo.nio.cn; blocked http://www.nio.cn, https evil.com, nio.cn.evil.com, evilnio.com, www.nio.cn.evil.com, evil-nio.cn, nio.cnx, file:, tauri:, javascript:) + test_origin_guard_allows_only_exact_loopback_origin; cookie-js-http exit 0 (26/26): 6 disallowed navigations incl. 302 to https://evil.com blocked (nav_blocked=6), same-origin 302 allowed (nav_allowed=5), new_window_denied=1 (popup denied); nio-probe exit 0 (rerun): real https main document loaded, only about:blank frames blocked (nav_blocked=2). Sources: evidence/cargo-test.log, evidence/logs/cookie-js-http.stdout.json, evidence/logs/nio-probe.stdout.json. |

### G3 — 认证与 Black-Box（A1–A7）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| A1 | WKWebView（和/或原生网关）短信验证码请求与验证登录被接受；`require_captcha` 处理；成功得到有效 `nio-account-info`；错误文案匹配。 | **PENDING_USER** | PENDING_USER: SMS code request/verification requires a real NIO account/phone; not exercised (user-executable per REPORT §6.4). nio-probe only loaded the public homepage. Sources: evidence/logs/nio-probe.stdout.json; no SMS flow in evidence/. |
| A2 | 密码登录在 WKWebView 中被接受；错误密码显示映射错误；密码不落盘。 | **PENDING_USER** | PENDING_USER: password login requires a real NIO account; not exercised in POC (user-executable per REPORT §6.4 / README §8). Sources: README.md §8, REPORT §6.4. |
| A3 | 网易验证码在 WKWebView 中加载并完成（`cstaticdun.126.net/load.min.js`，默认 id `7dbe434c7764491daa9aea89c26f4836`，type `netease`）；返回 `captcha_id`/`ticket`；`require_captcha` 流程完成。 | **PENDING_USER** | PENDING_USER: captcha widget completion requires human interaction (REPORT §6.4). nio-probe exit 0 observed cstaticdun.126.net load.min.js, ir.2.0.13.min.js, core-optimi... and a necaptcha captcha jpg requested by the live page, but widget render/captcha_id/ticket/require_captcha completion was not exercised. Source: evidence/logs/nio-probe.stdout.json. |
| A4 | 同盾 `fm.js` Black-Box 在 WKWebView 中生成并被服务端接受（`palm.nio.com`，appName `nio_h5_login` / `community-app-h5`）。 | **PENDING_USER** | PENDING_USER: Tongdun fm.js loaded (palm.nio.com/static/fm.js + web3_8/profile.json) in nio-probe exit 0; sidecar plain-Node client-side probe returned a 26-char value on a local page (not server acceptance). Black-Box server acceptance in WKWebView is only decidable by a real login (REPORT §6.4). Sources: evidence/logs/nio-probe.stdout.json, evidence/verification/sidecar-budget-rerun.json (plainNode.playwrightBlackboxProbe). |
| A5 | 原生登录网关一致性：`requestLoginCode`、`loginWithSms`、`loginWithPassword`、`hashPassword`/pepper、hybrid OAEP、`extractNioLogin`、错误映射、headers、endpoints；Mock HTTP 测试；实时网关接受。 | **FAIL** | FAIL — native login gateway unimplemented: requestLoginCode/loginWithSms/loginWithPassword/hashPassword/pepper/hybrid OAEP are not implemented in this POC (README scope; same gateway scope as A6/A7 which are FAIL); no mock parity tests and no live acceptance possible. A real account cannot exercise a non-existent gateway; A1/A2 WebView site login is not equivalent to A5. Sources: README.md, REPORT §2, evidence/results.json A6/A7. |
| A6 | `login-device.json` 身份形状与复用（`{deviceId:"<4 alnum>-<23 alnum>", terminal:"{\"name\":\"otherH5\",\"model\":\"other\"}"}`）；`terminal` 为 JSON 字符串；写失败非致命。 | **FAIL** | FAIL — login-device.json identity shape/reuse not implemented or tested in POC (no 'login-device'/'deviceId' symbols in src/; README scope excludes native login gateway). No executed evidence. |
| A7 | 原生登录 Black-Box 使用独立临时分区（`mystery-box`）、每次全新 fingerprint、空结果容忍；登录分区 cookie 不变。 | **FAIL** | FAIL — native login ephemeral mystery-box partition/fresh fingerprint not implemented or tested in POC (README scope; grep src/ shows no mystery-box/Black-Box implementation). No executed evidence. |

### G4 — 持久化、轮换、续期、事务、token 注入（R1–R10）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| R1 | HttpOnly cookie 在同一 data store 中跨正常退出/重启持久；真实登录跨重启存活。 | **PENDING_USER** | Automated persistence part PASS: cookie-persist-set/cookie-persist-verify 6 pairs (exit delays 0, 0, 100, 200, 500, 2000 ms): set exits via real SIGKILL (exit 137), verify exit 0 (4/4 checks: persist_httponly_cookie_persisted, persist_js_cookie_persisted computed, store_b_isolated, default_store_isolated); cookie observed 181.1-188.8 ms after launch; HttpOnly poc_persist_cookie + JS cookie survive with identical attributes. Live part PENDING_USER: real login survives normal quit/restart not exercised (user-executable per REPORT §6.7). Sources: evidence/logs/cookie-persist-set.*.stdout.json, cookie-persist-verify.*.stdout.json, evidence/logs/cookie-persist-exit-status.txt. |
| R2 | 立即退出（cookie 设置后立即 SIGKILL/强制退出）下的持久化；测试 0/100/500/2000 ms 退出；记录耐久窗口与是否存活；不损坏 store。 | **PASS** | PASS — real SIGKILL: cookie-persist-set terminates via libc kill(getpid(), 9) immediately after observing the cookie (exit 137 = 128+9 in evidence/logs/cookie-persist-exit-status.txt) across exit delays 0, 0, 100, 200, 500, 2000 ms; after kill() the thread blocks until SIGKILL is delivered (no abort() fallback); 6 set/verify pairs: set exit 137, verify exit 0 (4/4 checks incl. computed persist_js_cookie_persisted); cookie observed 181.1-188.8 ms after launch; next process reads HttpOnly poc_persist_cookie (httpOnly=true, lax, ~30 d expiry, domain 127.0.0.1, path /) and JS cookie with identical attributes; store B/default empty; no corruption. Sources: evidence/logs/cookie-persist-set.*.stdout.json, cookie-persist-verify.*.stdout.json, evidence/logs/cookie-persist-exit-status.txt. |
| R3 | 两账号轮换：分区选择规则；新 store 登录前清空；旧 store 仅在成功 commit 后清空；A(store0)→B(store1) 等；`SavedLogin.partition` 匹配。 | **FAIL** | FAIL (partial, split) — implemented sub-item PASS: partition_selection_matches_r10 unit test; cookie-rotation exit 0 (7/7, rerun: store A/B distinct values and cross-store isolation; clearing B leaves A intact; default untouched). Unimplemented (acceptance unmet): rotation transaction — pre-login clearing of the new store, commit ordering (old store cleared only after successful commit), SavedLogin.partition are absent (README scope; R4/R8 FAIL). User-executable sub-item: two-account real login + Store A/B isolation observation per REPORT §6.5 (does not make R3 PASS). Sources: evidence/logs/cookie-rotation.stdout.json, evidence/cargo-test.log, README.md. |
| R4 | 失败不破坏旧账号：取消/关闭、超时、HTTP>=400、网络错误、车辆发现失败、并发操作；旧会话与旧 store 保持完好；精确错误文案；发现失败仍提交登录并设 `vehicleError`。 | **FAIL** | FAIL — failure never destroys old account not implemented/tested: no rotation transaction or old-session preservation in POC; HTTP>=400 path not observable via Tauri on_page_load (README §6 deviation); no vehicle discovery. No executed evidence. |
| R5 | 清空单 store 仅移除该 store 的全部 cookies、localStorage、cache、indexedDB；清 A 后 A 空且持久，B 与 default 不变。 | **PASS** | PASS — cookie-clear exit 0 (14/14, round-3 rerun retained; predates the round-4 binaries): sets cookies + localStorage + IndexedDB (poc_idb, value store-a-idb) + CacheStorage (poc_cache_a) in A and B; destroys windows; records_before_a=[127.0.0.1: WKWebsiteDataTypeCookies, WKWebsiteDataTypeIndexedDBDatabases, WKWebsiteDataTypeFetchCache, WKWebsiteDataTypeLocalStorage]; clear_store_sync removed 1 record + 3 cookies, records_after_a=[], verifies 8 consecutive empty reads [0,0,0,0,0,0,0,0]; /read-storage after clear (reopened A) shows ls:null, cookie:'', idb:null, idbDatabases:[], cacheKeys:[]; after_reopen_a empty; store B cookies, localStorage ('store-b-ls'), IndexedDB ('store-b-idb') and CacheStorage ('poc_cache_b') intact; default untouched. Source: evidence/logs/cookie-clear.stdout.json. |
| R6 | 隐藏续期：隐藏 WebView 在当前分区加载 `www.nio.cn`，30 s deadline，8 s settle 读取，cookie 观察；区分 rotated/extended/unchanged/expired；窗口不可见不抢焦点。 | **FAIL** | FAIL (partial, split) — automated synthetic lifecycle PASS: login-lifecycle exit 0 (10/10, rerun): hidden renewal rotation captured via cookie-change (inject->capture 89.8 ms; elapsed 2106.2 ms incl. ~1.2 s pre-inject introspection; renewal_change=rotated); extension (same token, later expiry) captured via cookie-change (198.8 ms; elapsed 784.4 ms; renewal_change=extended); unchanged returns at 8161.9 ms settle (renewal_change=unchanged); timeout 1684.4 ms -> '官网响应超时，请稍后重试' (renewal_change=None); interactive cancel 593.8 ms -> '已取消登录' (renewal_change=None); hidden_renewal_window_not_visible_or_focused PASS (window_visible=false, is_key=false, is_main=false, app inactive unchanged); hidden_renewal_active_app_no_focus_steal PASS (app_is_active=true before/during with visible main window; key/main window stayed main); hidden_renewal_background_throttling_disabled PASS (inactive_scheduling_policy_raw=2 None; 50 ms timer ticks=7 at [53,104,155,207,259,310,1139] ms, 250 ms ticks=4 in 1206.4 ms; cadence not full-rate, recorded); defaults hidden 30000 ms, interactive 300000 ms, settle 8000 ms, poll 250 ms. Unimplemented (acceptance unmet): account-level status strings '官网暂未签发新凭据'/'官网会话需要重新登录', lastRenewedAt/rejected handling and the NioSession layer are not in the POC controller (classify_renewal only labels the outcome); live extended-expiry path against a real account not exercised. Real www.nio.cn hidden renewal is a user-executable sub-item per REPORT §6.6 (does not make R6 PASS). Round-4 refreshed login-lifecycle log; login-lifecycle with POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1 also 10/10. Sources: evidence/logs/login-lifecycle.stdout.json, evidence/verification/logs/login-lifecycle-hold-open-env.stdout.json, evidence/cargo-test.log. |
| R7 | 跨日（≥24 h）静默续期稳定性（含睡眠/唤醒）：续期成功或干净重登；无可见窗口闪现；fetch log 记录；状态文案匹配。 | **FAIL** | FAIL — no automatic renewal scheduler exists in the POC: only manual 'Renew A/B (hidden)' buttons (src/control_ui.html:75-76; the only setInterval is a 1 s status refresh at line 454); no NioSession 60 s loop / fetch-log '蔚来官网已更新会话' / account-level status strings. Keeping the app running >=24 h cannot trigger silent renewal, so R7 is not user-testable with this POC; optional >=24 h observation can only record 'no automatic renewal occurred' (still FAIL). Manual hidden renewal belongs to L7/R6, not R7. Sources: src/control_ui.html, src/login.rs, src/account.rs, README.md. |
| R8 | 账号切换事务：`interacting` 锁、`beforeSwitch` 等待在途任务、staged commit（等待续期）、失败回滚；并发操作拒绝 `账号操作正在进行`。 | **FAIL** | FAIL — account switch transaction (interacting lock, beforeSwitch, staged commit, rollback, '账号操作正在进行') not implemented in POC; no lock symbols in src/. Sources: README.md, grep src/. |
| R9 | 将 `SavedLogin.token` 注入 `WKHTTPCookieStore` 免重登；注入 `nio-account-info` 属性匹配 `seedSiteCookie`；请求携带 cookie；站点视为已登录。 | **PENDING_USER** | Automated injection part PASS: cookie-inject exit 0 (9/9, round-3 rerun retained: nio-account-info injected with domain .nio.cn, path /, secure=true, httpOnly=false, sameSite=lax, expires floor(expiresAt/1000); no-expiry default now+604800 s; exact encodeURIComponent(JSON) value; parseWebLogin round-trip; store B/default isolated; cleanup); ui-commands exit 0 (10/10, refreshed round 4: inject_token redacted readback, visible_after_ms 2.80; identity_paths_resolved_readonly). Debug-only retrieval route (round 4): POC_OPEN_DEVTOOLS=1 + POC_HOLD_OPEN=1 keeps a visible interactive login window open after cookie capture (gate = show && !hidden && env == '1', compiled out of release; hidden renewal and hidden autotest windows unaffected). Runtime evidence: hold-open-check debug 6/6 (hold_open=true, devtools_open=true, capture_held 60.0 ms after synthetic injection, window still open 1500 ms after capture, no business IPC while held — ping/plugin:app\|version ACL-rejected on login-a, manual close finalizes cookie-change ok=true in 62.4 ms with the full token in memory only); release-hold-open-check 3/3 (both env vars set: compiled out, hold_open=false, devtools_open=false, is_inspectable=false, auto-closes 62.2 ms); login-lifecycle with both env vars 10/10 (hidden renewal unaffected); normal login-capture 12/12 (auto-close 56.6 ms, window_closed=true, devtools_open=false). Safari Develop-menu attachment remains unverified; hidden renewal windows are never held open or inspectable via the built-in Inspector. PENDING_USER: real-token retrieval and injection login (requests to www.nio.cn carrying cookie; site treats as logged in) not yet exercised by the user; full token is not exposed by control UI/get_status — the executable retrieval/injection procedure is REPORT §6.8 (held-open Login A + Web Inspector Storage, clipboard-only decode, manual close). Sources: evidence/logs/cookie-inject.stdout.json, ui-commands.stdout.json, evidence/verification/logs/hold-open-check.stdout.json, release-hold-open-check.stdout.json, login-lifecycle-hold-open-env.stdout.json, devtools-hook-check.stdout.json, evidence/logs/login-capture.stdout.json, release-cookie-js-http.stdout.json. |
| R10 | 分区 legacy/undefined 映射与续期 store 选择：无 previous → store 0；previous 0 → 下次登录 1 / 续期 0；previous 1 → 下次登录 0 / 续期 1；legacy None → 续期 0 / 下次登录 1。 | **PASS** | PASS — cargo test exit 0 (35 passed): partition_selection_matches_r10 asserts no previous -> next store 0; previous partition 0 -> next login 1 / renewal 0; previous partition 1 -> next login 0 / renewal 1; legacy None -> renewal 0 / next login 1. Source: evidence/cargo-test.log (account::tests::partition_selection_matches_r10). |

### G5 — Chromium sidecar 回退（S1–S6）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| S1 | 打包布局与体积预算：Node + `playwright-core` + Chromium `.app`、嵌套 helpers、`externalBin` 单可执行限制；解压/压缩大小、helper 清单、资源布局；PASS/FAIL；能从捆绑资源运行且不依赖系统 Node/Chromium。 | **FAIL** | FAIL — sidecar measure.sh re-run exit 0 (evidence/verification/sidecar-budget-rerun.json): full default payload 684.11 MB uncompressed / 297.19 MB zip exceeds 600/250 MB budgets (FAIL); trimmed chromium-only 484.49 MB / 206.63 MB PASS conditionally; official Node 113.13 MB + playwright-core 1.60.0 + Chromium 1223 helpers/frameworks enumerated; not run from bundled resources without system Node/Chromium (launches used system node v22.24.0 and /tmp scratch+browsers). Overall budget gate FAIL; ADR 0010 (Proposed) records thresholds/rationale. Sources: evidence/verification/sidecar-budget-rerun.json, evidence/sidecar-budget.json, evidence/verification/logs/sidecar-measure-rerun.log, notes/sidecar-budget.md. |
| S2 | Sidecar RSS 与生命周期：空闲/活跃 RSS、spawn、取消、硬超时、父进程退出清理、环境变量清理、0600 Unix socket 或长度前缀 stdio、cookie 不落盘/argv/env。 | **FAIL** | FAIL — RSS measured vs budget FAIL: offscreen-headed sidecar total 903.87 MB idle (threshold 300 MB), loaded 959.3 MB (threshold 450 MB); Playwright default headless-shell: 390.07 MB idle (threshold 300 MB FAIL) / 436.32 MB loaded (threshold 450 MB PASS; cannot show visible login window); physical footprint 308 MiB idle. Orphan check clean (orphanPidsAfterClose=[] all successful launch modes). Env sanitization (NIO_WEB_PASSWORD), 0600 socket/length-framed stdio protocol and cookies-only-over-IPC tests not implemented/tested. Sources: evidence/verification/sidecar-budget-rerun.json (budget.evaluations.idleRss/loadedRss, launches.*.orphanPidsAfterClose), notes/sidecar-budget.md. |
| S3 | Sidecar 签名/公证布局：嵌套 helpers 单独签名、hardened runtime、`codesign --verify --deep --strict`、发布时公证/stapling；稳定 designated requirement 或 Developer ID 计划。 | **PASS** | PASS — sidecar measure.sh re-run exit 0: ad-hoc nested-first signing of 13 items (4 dylibs, 3 loose helpers, 4 helper apps, framework, main app) codesign --verify --deep --strict rc=0; stable designated requirement 'designated => identifier "local.niomate.app"' verify rc=0; spctl rc=3 recorded; hardened-runtime ad-hoc verifies rc=0 but launch fails on library validation (recorded); notarization untested (tested=false, status=UNKNOWN) with reason/Developer-ID requirements documented (no Developer ID cert). Acceptance items (verify passes; Gatekeeper/notarization result recorded; designated requirement/plan documented) met. Note: S3 is PASS; sidecar budget FAILs are S1/S2, not S3. Sources: evidence/verification/sidecar-budget-rerun.json (resign, budget.evaluations.signing), notes/sidecar-budget.md §7, ADR 0010 (Proposed). |
| S4 | 隐藏 headed / offscreen / `--headless=new` 续期与 Black-Box 服务端接受度；记录 headless 检测；PASS/FAIL。 | **FAIL** | FAIL — sidecar hidden renewal/Black-Box server acceptance cannot be executed: sidecar/ contains only budget/launch measurement scripts (measure.sh, launch-test.mjs, resign.sh, check-plain-node.mjs, collect.py); no BrowserLoginProvider (S5 FAIL). Local-page launch modes pass (headless/offscreen/--headless=new: ok, JS 30, canvas, WebGL; launch 245.6-700.9 ms; page ready 73.8-171.3 ms in the rerun, first run 83-165 ms) and the client-side Tongdun probe returned a 26-char value in 2296 ms on a local page in the rerun (first run 1428 ms; not server acceptance); real hidden renewal and Black-Box server acceptance remain untested and are blocked on S5 plus sidecar budget/notarization FAIL/UNKNOWN. Raw measurement JSON acceptance fields recorded by the sidecar script as PENDING_USER were annotated to FAIL/S4 (acceptance_annotation; original script values preserved, raw measurements unchanged) so raw evidence does not contradict the matrix. Sources: evidence/verification/sidecar-budget-rerun.json (launches, plainNode.playwrightBlackboxProbe, acceptance, acceptance_annotation), evidence/sidecar-budget.json (first run), notes/sidecar-budget.md, ADR 0010. |
| S5 | `BrowserLoginProvider` 契约 `{mode,priorState?,timeoutMs} -> {ok,login,state,errorKind}`；自有 `parseWebLogin`；不依赖 `scripts/`；success/cancel/timeout/error 契约测试；cookies 仅经 IPC。 | **FAIL** | FAIL — BrowserLoginProvider contract ({mode,priorState?,timeoutMs} -> {ok,login,state,errorKind}) is not implemented in POC: no sidecar provider module, contract tests (success/cancel/timeout/error), own parseWebLogin, or IPC-only cookie transport; sidecar/ contains measure-only scripts (measure.sh, launch-test.mjs, resign.sh, check-plain-node.mjs, collect.py). Sources: poc/tauri-poc/sidecar/ listing, README.md scope. |
| S6 | 回退触发与决策：任一 G1–G4 实时闸门 FAIL → sidecar；sidecar 预算/签名 FAIL → Electron helper 或替代；ADR 记录 PASS/FAIL 输入与选定路径；附预算/签名证据。 | **FAIL** | FAIL — decision not recorded: docs/adr contains 0008 (D1), 0009 (D2), 0010 (D1 sidecar budget), 0011 (D4), 0012 (D5), 0013 (F1 notification degradation), all Status: Proposed (not decided); ADR 0008 now records current PASS/FAIL inputs for G1-G4 and S1-S4 (G1/G2/G3/G4 not fully PASS: implementation-gap FAILs L4/L6/A5/A6/A7/R3/R4/R6/R7/R8 and PENDING_USER live gates; S1/S2 FAIL, S3 PASS with spctl rc 3 / hardened-runtime launch FAIL / notarization UNKNOWN, S4/S5 FAIL), and ADR 0010 records budget/signing inputs, but no chosen fallback path is recorded and S6 acceptance requires the ADR to record PASS/FAIL inputs and the chosen path. Sources: docs/adr/0008-d1-desktop-login.md .. docs/adr/0013-f1-notification-degradation.md, evidence/verification/sidecar-budget-rerun.json. |

### G6 — 托盘与面板（T1–T12）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| T1 | 面板几何与外观：342×470、无边框、透明、`#00000000`、无阴影、无圆角系统项、skipTaskbar、不可缩放/移动/最小化/最大化/全屏、标题 `NIO Mate`、`backgroundThrottling: true`。 | **FAIL** | FAIL (partial) — runtime introspection (no hardcoded window_options): tray exit 0 (28/28, rerun): window_options_runtime_introspected (NSWindow frame 342x470 pt, title 'NIO Mate', level 101, collection_behavior_raw=321, has_shadow=false, is_opaque=false, background_color_alpha=0.0, style_mask_raw=32768 FullSizeContentView only, movable=false, hides_on_deactivate=false, visible/key/main after show=true; WKWebView draws_background_kvc=false, inactive_scheduling_policy_raw=1 (Throttle), user_scripts_count=9); screenshot evidence/tray-panel-autotest.png (7,438,172 B) captured with panel visible before/after. Unmet acceptance clauses / not directly probed (recorded in builder_requested_without_direct_probe): no white background flash on show is NOT asserted (T12 scope); skip_taskbar is a no-op on macOS (no NSWindow attribute); maximizable has no direct readback (inferred from absent Titled/Resizable bits); rounded corners are not configured (12 px from vibrancy/CSS). Sources: evidence/logs/tray.stdout.json, evidence/tray-panel-autotest.png. |
| T2 | 面板层级 `pop-up-menu` 且在所有工作区（含全屏 Space）可见；NSWindow level 等于 `NSPopUpMenuWindowLevel` 或等价；collection behavior 含 `canJoinAllSpaces` + `fullScreenAuxiliary`；在全屏应用与每个 Space 上可见。 | **PENDING_USER** | PENDING_USER (partial) — automated part PASS: tray exit 0 (28/28, rerun): ns_window_level=101 (NSPopUpMenuWindowLevel); collection_behavior_raw=321 (0x141) flags CanJoinAllSpaces (1<<0), IgnoresCycle (1<<6), FullScreenAuxiliary (1<<8); native readback matches expected 101/321. Unmet clause: visual confirmation that the panel appears over a full-screen app and on every Space was not performed (notes/build-tray.md §5.9). User-executable per REPORT §6.10. Source: evidence/logs/tray.stdout.json (native, summary). |
| T3 | 定位公式：以托盘矩形水平居中、work area 8 px clamp、`y = tray.bottom + 6`、`maxHeight = max(240, workArea.bottom - y - 8)`、仅在需要时缩小、使用当前窗口尺寸、匹配显示器。 | **PASS** | PASS — cargo test exit 0 (35 passed): placement_centers_panel_under_tray_with_6px_gap, placement_clamps_x_to_work_area_with_8px_margin, placement_narrow_work_area_matches_electron_max_min_order, placement_shrinks_height_and_keeps_240_floor, placement_preserves_smaller_current_height, placement_scales_gap_margin_and_floors_on_retina, pick_monitor_selects_the_monitor_containing_the_tray_rect, phys_rect_helpers; tray autotest exit 0 (28/28, rerun) runtime match: tray rect (2679,0,66,30), work area (0,30,3440,1320) scale 1.0, expected x=2541 y=36 h=470 max_height=1306 clamped=false shrunk=false, actual (2541,36) 342x470. Sources: evidence/cargo-test.log, evidence/logs/tray.stdout.json (panel_bounds_match_placement_formula, monitor). |
| T4 | Toggle 与 350 ms 防抖；左键 toggle；可见时点击隐藏并设 `lastHiddenAt`；blur→click <350 ms 无操作、≥350 ms 显示；右键弹出原生菜单；非 darwin 打开主窗口。 | **FAIL** | FAIL (partial) — tray autotest exit 0 (28/28, rerun) verifies toggle/debounce: first toggle shows; visible toggle hides; 99 ms after hide suppressed (debounced); 440 ms shows; blur-hide then 71 ms suppressed, 440 ms shows; cargo test toggle_state_machine_matches_electron_debounce (0/1/100/349/349.9/350/400 ms). But the right-click menu has 3 items (Show/Hide Panel, separator, Quit) not the 7 required by acceptance; non-darwin click path not implemented/applicable (macOS POC). Sources: evidence/logs/tray.stdout.json (tray.menu_item_count=3, debounce, focus_hide), notes/build-tray.md §5.5. |
| T5 | 失焦隐藏面板（DevTools 打开时除外）；设置 `lastHiddenAt`；销毁窗口有保护。 | **FAIL** | FAIL (partial) — blur-hide verified: real Focused(false) event via helper window triggered hide('window_focused_false') in 15.5 ms (<500 ms), lastHiddenAt updated; hide-when-hidden no-op tested. DevTools-open exception is NOT implemented (POC hides unconditionally; notes build-tray §5.2). Note: debug builds are inspectable (WKWebView.isInspectable=true; POC_OPEN_DEVTOOLS=1 opens the native Inspector for a visible login window), so with DevTools open the panel still hides on focus loss (T5 unchanged). Source: evidence/logs/tray.stdout.json (focus_hide, checks), notes/build-tray.md §5.2. |
| T6 | 显示序列与端口等待：最多 60×100 ms 等待；定位；显示；聚焦；发送 `nio:tray:refresh`；加载失败销毁、记录、下次点击重试。 | **FAIL** | FAIL — show sequence/port wait not implemented: panel created eagerly after server bind; no 60x100 ms port wait, no '本地服务尚未启动' log, no failed-loadURL destroy/retry, no nio:tray:refresh event on show. Show places/shows/focuses and updates menu label. Sources: notes/build-tray.md §2/§5.1/§5.8; grep src/ shows no nio:tray:refresh. |
| T7 | `resize` IPC clamp：有限数字；ceil；最小 220；最大 `max(240, workArea.bottom - top - 8)`；保持 x/width/y；非法值静默忽略；非面板 sender 忽略。 | **FAIL** | FAIL — resize IPC clamp not implemented (no resize command/IPC; PANEL_MIN_HEIGHT=220 reserved only; build-tray §5.8 / README scope). compute_placement preserves a previously shrunk current height (cargo test placement_preserves_smaller_current_height), but 100->220 / 300.2->301 / huge / NaN / string / non-panel-sender cases do not exist. Sources: grep src/ (no resize IPC), evidence/logs/tray.stdout.json (window_options.resize_min_height_logical=220), notes/build-tray.md. |
| T8 | 托盘图标模板、tooltip、标题、30 s 更新、数据/账号变更更新；`trayTemplate.png` 候选解析；tooltip `NIO Mate` 后为状态 tooltip；darwin 标题匹配 `buildTrayTitle`；立即 + 30 s 更新；刷新失败仍 update。 | **FAIL** | FAIL (partial) — tray autotest exit 0 (28/28): 18x18 code-generated template icon (icon_is_template=true), tooltip 'NIO Mate', title '蔚来'. Missing vs acceptance: trayTemplate.png candidate resolution (icon generated in code, not PNG), status-driven tooltip/update on data/account change and 30 s periodic update not implemented (build-tray §5.5). Sources: evidence/logs/tray.stdout.json (tray), notes/build-tray.md §5.5. |
| T9 | 托盘菜单精确顺序、标签、动作与 `fmtPollSec` 格式化；7 项菜单；刷新 POST `/api/fetch-now`；打开显示窗口；退出置 `isQuitting` 并退出；轮询标签格式。 | **FAIL** | FAIL (partial) — right-click menu exists with 3 items (panel-toggle Show/Hide Panel, separator, Quit; tray.menu_item_count=3); Quit implemented (app.exit(0)); menu label tracks visibility (menu_label_tracks_visibility). Missing: full Electron menu order/labels (7 items), POST /api/fetch-now refresh, fmtPollSec poll-label formatting. Sources: evidence/logs/tray.stdout.json, notes/build-tray.md §5.5. |
| T10 | 面板路由、动作、source 检查：`/tray.html`、origin 守卫、拒绝 `window.open`；invoke 动作 refresh/checkin/welfare/select；send 动作 close/open/quit/resize；结果规范化；未知动作。 | **FAIL** | FAIL — panel routing/actions/source checks not implemented: panel page is /panel.html (not /tray.html), no window.nioTray bridge, no refresh/checkin/welfare/select/close/open/quit/resize actions, no '请从状态栏面板操作'/'未知操作'/nio:command. Only ping + GET /api/panel exposed; panel capability ping verified (panel_capability_ipc_ping). Sources: evidence/logs/tray.stdout.json, grep src/ (no tray.html/nioTray), notes/build-tray.md §5.8. |
| T11 | 面板数据刷新：加载时 `/api/tray`、`nio:tray:refresh`、每 30 s；board/toast 变化时 `resize(scrollHeight+2)`；toast 2600 ms；`scripts/tray-panel.test.ts` 移植逻辑通过。 | **FAIL** | FAIL — panel data refresh not implemented as specified: panel loads GET /api/panel once (synthetic rows; server saw /panel.html + /api/panel), no /api/tray, no nio:tray:refresh, no 30 s refresh, no resize(scrollHeight+2), no 2600 ms toast; scripts/tray-panel.test.ts not run/ported. Sources: evidence/logs/tray.stdout.json (panel.page, server.request_count=5), notes/build-tray.md §5.8/§5.14. |
| T12 | 面板透明/毛玻璃视觉一致性：alpha 圆角、无白闪、明暗可读、内容不裁剪；截图 diff 或签署视觉检查；342 宽度布局匹配 Electron。 | **FAIL** | FAIL (partial) — visual evidence present but acceptance not met: tray exit 0 (28/28, rerun): vibrancy_applied=true, NSVisualEffectView present tag 91376254, material Popover raw 6, state FollowsWindowActiveState raw 0, radius 12.0; screenshot evidence/tray-panel-autotest.png (7,438,172 B, 3440x1440, captured with panel visible before/after). Crop evidence/verification/tray-panel-autotest-crop.png regenerated from this screenshot by scripts/crop-tray-screenshots.sh (520x540, offset y=0 x=2451 for panel bounds (2541,36) 342x470; 292,041 B). Missing: no Electron reference/pixel diff (Electron app not launched), no flash-on-show test, no signed visual check, no 342-width layout comparison against Electron. Sources: evidence/logs/tray.stdout.json (native, screenshot, summary), evidence/tray-panel-autotest.png, evidence/verification/tray-panel-autotest-crop.png, scripts/crop-tray-screenshots.sh. |

### G7 — Origin 与 IPC（O1–O8）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| O1 | 本地 HTTP 同源主窗口：`http://127.0.0.1:<port>/`、相对 fetch、cookies、CSP、canvas `getImageData`、Leaflet、dnd-kit；无 CORS/CSP 错误；与 Electron 对比。 | **FAIL** | FAIL (partial proxy only) — origin-http exit 0 (9/9, rerun on preferred port 17659): origin http://127.0.0.1:17659, invoke ping->pong, relative fetch /api/ping 200, canvas 64x64 getImageData 2048 opaque px, synthetic drag events dragstart/dragenter/dragover/drop/dragend each 1; server saw / and /api/ping; computed checks capability_config_wildcard_matches_bound_origin and runtime_invoke_on_bound_port_acl_accepted pass. Not verified: real Leaflet tiles/controls, dnd-kit drag (synthetic events only), CSP/CORS error audit, comparison with Electron. Sources: evidence/logs/origin-http.stdout.json (origin_report), src/control_ui.html. |
| O2 | Capability 与 sender 校验：仅主窗口 label、精确 remote origin（无 wildcard）、top-frame/origin 检查；panel 分离；subframe/login 拒绝；错误文案匹配。 | **FAIL** | FAIL (partial) — capability uses wildcard remote_urls ['http://127.0.0.1:*'] for windows [main,panel] (capabilities/app.json; origin-http capability), not the exact origin (no wildcard) required; origin-http exit 0 (9/9 on preferred port 17659, busy-port fallback 63737, and forced fallback 62604) verifies config-derived wildcard matches bound origin (capability_config_wildcard_matches_bound_origin) and runtime ACL-accepted ping on the bound port, and login window invoke is ACL-rejected (cookie-js-http 26/26 no_ipc_invoke_rejected: 'ping not allowed on window "login-a"...'; release 26/26: 'Command ping not allowed by ACL'); main/panel ping works; iframe/subframe invoker matrix and §5.3 exact errors not tested. ADR 0009 (Proposed) records the exact-origin target; capability still wildcard. Sources: evidence/logs/origin-http.stdout.json, evidence/logs/origin-http-busy-fallback.stdout.json, evidence/logs/cookie-js-http.stdout.json, capabilities/app.json. |
| O3 | 端口回退：17659 忙 → 随机端口；主窗口、面板、账号 origin 跟随实际端口；capability 覆盖实际 origin；记录静态 capability 是否覆盖随机端口与缓解/ADR。 | **PASS** | PASS — busy-port fallback trigger executed: a dummy TCP listener held 127.0.0.1:17659 (PID 50051) while origin-http ran on the round-4 debug binary with POC_FORCE_PORT_FALLBACK unset; the server bound random port 63737 (used_preferred=false, forced_fallback_env=null) and all 9/9 checks passed (exit 0): main page loads at http://127.0.0.1:63737/, invoke ping->pong, relative fetch /api/ping 200, requests Host 127.0.0.1:63737, capability_config_wildcard_matches_bound_origin and runtime_invoke_on_bound_port_acl_accepted pass (port_mode_ok=true, report_origin_test received). Listener log: lsof rc 0 while held, rc 1 before/after kill. Preferred-port run on 17659 (9/9, used_preferred=true) and POC_FORCE_PORT_FALLBACK=1 run on 62604 (9/9, used_preferred=false) are retained from round 3; tray autotest panel IPC on preferred port 17659 (panel IPC on a random fallback port is code-derived: panel URL uses the bound handle.port; not separately runtime-exercised). Wildcard capability covers random port; exact-origin runtime alternative documented in README §5 and ADR 0009 (Proposed; preferred, busy-fallback and forced-fallback paths exercised; exact-origin item still open). Sources: evidence/logs/origin-http-busy-fallback.stdout.json, evidence/verification/logs/origin-http-busy-fallback.json, evidence/verification/logs/origin-http-busy-fallback-listener.log, evidence/logs/origin-http.stdout.json, origin-http-forced-fallback.stdout.json, tray.stdout.json, README.md §5. |
| O4 | 登录 WebView 无业务 IPC / 无业务 capability：无 shim、无业务命令；`window.__TAURI_INTERNALS__` 由 Tauri/wry 引导脚本注入，但所有业务 `invoke` 被 ACL 拒绝；JS 探针无法调用业务命令；主窗口与面板仍正常。 | **PASS** | PASS — truthful evidence (Tauri internals present, all business IPC ACL-rejected): cookie-js-http exit 0 (26/26, rerun: login-a probe internals='object', invokeFn='function', isTauri=true, but invokeOk=false and appVersionOk=false; debug invokeError 'ping not allowed on window "login-a"...'; nioAccount/nioTray/__TAURI__ undefined; no_ipc_shims_absent; no_preload_globals — require/process/module/exports/Buffer/__dirname/__filename undefined); login-capture exit 0 (12/12, rerun: no_ipc_in_login_window, no_preload_globals, electron_webpreferences_equivalence; user_scripts_count=9 Tauri/wry bootstrap scripts; POC adds none); release cookie-js-http exit 0 (26/26, rerun: invokeError 'Command ping not allowed by ACL', invokeErrorFormat=generic_command_not_allowed_by_acl); nio-probe exit 0 on https://www.nio.cn/ (rerun) probe_no_ipc=true (invokeOk=false, internals='object'); meanwhile main ping (origin-http 9/9) and panel ping (tray 28/28 panel_capability_ipc_ping) work. Sources: evidence/logs/cookie-js-http.stdout.json, login-capture.stdout.json, release-cookie-js-http.stdout.json, nio-probe.stdout.json, origin-http.stdout.json, tray.stdout.json. |
| O5 | 自定义协议对比（D2）：相对 fetch/CORS/cookies/CSP/canvas/Leaflet/dnd-kit/capability；PASS/FAIL 矩阵；本地 HTTP 保持默认除非自定义协议全部通过；ADR 说明理由。 | **FAIL** | FAIL (partial) — origin-custom exit 0 (5/5): tauri://localhost/custom.html, location.origin='tauri://localhost', invoke pong, relative fetch 200, canvas non-empty, 5 drag events, unknown path /api/missing -> 500 'asset not found: api/missing'. Not verified: cookies, CSP, Leaflet, dnd-kit, capability comparison; ADR 0009 (Proposed) documents rationale but is not accepted. Local HTTP remains default. Sources: evidence/logs/origin-custom.stdout.json, notes/build-core.md §3.7, ADR 0009. |
| O6 | 同步 shim 注入先于首个脚本；React 零 diff；desktop class；TrayPanel 加载；`git diff <baseline> -- src/ apps/web/` 为空；登录窗口两者皆无。 | **FAIL** | FAIL — no synchronous shim/window.nioAccount/window.nioTray injection exists (panel probe nioAccount/nioTray undefined; main window is the custom POC control UI; no Desktop/TrayPanel loads, no desktop class, no baseline git-diff check). Sources: evidence/logs/tray.stdout.json (panel_has_no_business_shim), evidence/logs/cookie-js-http.stdout.json, grep src/. |
| O7 | 主窗口与面板导航守卫；拒绝 `window.open`；外部 http/https 经 shell/opener 打开；下载/权限策略；非 http 阻止；面板仅允许同源；登录下载/权限拒绝。 | **FAIL** | FAIL (partial) — login window guards verified: 6 disallowed navigations incl. 302 evil blocked, same-origin 302 allowed, popup denied (new_window_denied=1), download denied (download_denied=1), permission handler Deny registered (permission_denied=0) in cookie-js-http exit 0 (26/26, rerun). Main window/panel runtime navigation-block/popup tests and external http/https shell/openExternal handling not implemented or tested (no openExternal/shell in src/); panel on_navigation restricts exact local origin in code only. Sources: evidence/logs/cookie-js-http.stdout.json, src/commands.rs, src/tray.rs. |
| O8 | Bridge 方法/事件/错误一致性：全部 `nioAccount`/`nioTray` 方法、事件 `nio:command`/`nio:data-updated`/`nio:tray:refresh`、unsubscribe、错误文案、状态形状、锁语义；契约测试；`cleanError`；selection payload；未知命令忽略；并发操作返回 `账号操作正在进行`。 | **FAIL** | FAIL (partial) — POC command layer subset verified by ui-commands exit 0 (10/10, rerun: get_status shape, identity_paths_resolved_readonly, inject_token redacted, clear_store, login_cancel no-op, hidden renewal without prior error '没有可续期的会话...', unknown account rejected, ping) and token redaction; note ui-commands exercises the main-window command layer only (login-window IPC assertions live in login-capture/cookie-js-http). No window.nioAccount/nioTray bridge, events nio:command/nio:data-updated/nio:tray:refresh, unsubscribe, lock semantics '账号操作正在进行', TrayActionResult normalization, selection payload or unknown-command parity. Sources: evidence/logs/ui-commands.stdout.json, README.md scope. |

### G8 — 延后的桌面等价项（F1–F8，FAIL + DEFERRED 处置）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| F1 | 通知点击回调：隐藏到托盘提示（无点击回调）、库存告警（打开 URL 后主窗口）、车辆告警（主窗口）；`Notification.isSupported()` 守卫；若原生点击回调不可用，ADR 记录降级。 | **FAIL** | FAIL — DEFERRED: (Phase 5) notification click callbacks / Notification.isSupported() guard not implemented in POC (no Notification code in src/; no notification plugin in the offline registry); no executed verification. Disposition: deferred to Phase 5 per plan §5 Phase 2 item 8 ('可后置，见 Phase 5') and desktop-spec §9.4; plan §7.1 lists the notification click callback as a known gap requiring Phase 2 verification ('桌面端点击回调是已知缺口，Phase 2 验证'). Phase 2 degradation decision now recorded in docs/adr/0013-f1-notification-degradation.md (Proposed, not approved): no native click-callback glue in the POC; if click callbacks are unavailable, degrade to no-click notifications (hidden-to-tray info unchanged; stock alert/vehicle alert degrade to opening/focusing the main window via the tray/menu without a click action), or implement UNUserNotificationCenter delegate glue in Phase 5; residual risk recorded. F1 stays FAIL until implemented/verified or the ADR is accepted. |
| F2 | 窗口状态持久化与多显示器 clamp：默认 1180×790、最小 960×640、80×40 重叠规则、500 ms 防抖、关闭/退出前保存、非法解析 → null；`window-state.json` 形状；离屏恢复；最小化/销毁跳过。 | **FAIL** | FAIL — DEFERRED: (Phase 5) window-state persistence/multi-display clamp not implemented: main window fixed 1180x860 min 960x640 in src/commands.rs; no window-state.json load/save, 80x40 overlap rule, debounce, or clamp tests; src/lib/window-state.test.ts not run/ported. Disposition: deferred per plan §5 Phase 2 item 8 ('可后置，见 Phase 5') / desktop-spec §9.2. No executed evidence. |
| F3 | 应用菜单与快捷键：设置 `CmdOrCtrl+,` → `sync`；侧栏 `CmdOrCtrl+Alt+S`；刷新 `CmdOrCtrl+R`；`CmdOrCtrl+1..7` 页面；缩放/全屏 roles；file/edit/window 菜单；每个加速键发出精确 `nio:command`；标签匹配；仅 macOS 安装菜单。 | **FAIL** | FAIL — DEFERRED: (Phase 5) application menu/shortcuts (Cmd+, / Cmd+Alt+S / Cmd+R / Cmd+1..7, roles) not implemented in POC (no menu installation in src/). Disposition: deferred per plan §5 Phase 2 item 8 / desktop-spec §9.3. No executed evidence. |
| F4 | 自启/登录项复选框：初始状态来自 `openAtLogin`；切换持久化；标签 `登录时打开`。 | **FAIL** | FAIL — DEFERRED: (Phase 5) autostart/login item checkbox not implemented in POC (no login item APIs). Disposition: deferred per plan §5 Phase 2 item 8 / desktop-spec §9.3. No executed evidence. |
| F5 | 单实例、Dock 激活、关闭到托盘、首次隐藏通知一次、退出清理；二次启动退出且首次显示；关闭隐藏不退出；`window-all-closed` 无操作。 | **FAIL** | FAIL — DEFERRED: (Phase 5) single instance/Dock activate/close-to-tray/first-hide notification/quit cleanup not implemented in POC (no single-instance lock or before-quit cleanup). Disposition: deferred per plan §5 Phase 2 item 8 / desktop-spec §9.1. No executed evidence. |
| F6 | 外部链接策略：主窗口 `window.open` → `shell.openExternal` 后拒绝；opener 仅 http/https；面板/登录拒绝全部；`file:`/`javascript:`/`data:` 拒绝；无应用内弹窗。 | **FAIL** | FAIL — DEFERRED: (Phase 5) external links policy (main window window.open -> shell.openExternal then deny; opener only http/https; panel/login deny all) not implemented: main window/panel deny popups in code, but no shell/openExternal opener or http/https/file/javascript/data tests. Disposition: deferred per plan §5 Phase 2 item 8 / desktop-spec §9.1. No executed evidence. |
| F7 | Electron userData → Tauri 数据目录暂存式一次性迁移（D5/§7.4）：来源 `nio-mate`、`NIO Mate`、`nio-dash-plus`；复制 config/session/key/device/window-state/data/profiles/SQLite；校验 key+密文；0700/0600；完成标记；中断重试；双写守卫；降级测试。 | **FAIL** | FAIL — DEFERRED: (Phase 5) Electron userData -> Tauri data directory staged one-time migration not implemented/tested in POC (no migration code/marker/lock/downgrade test). Disposition: deferred per plan §5 Phase 2 item 8 ('可后置，见 Phase 5'), plan §7.4 and desktop-spec §9.5; ADR 0012 (Proposed) specifies the staged transaction, write guard and downgrade path; the dev/unbundled app_data_dir is now measured read-only via get_status (identity_paths, ui-commands 10/10: ~/Library/Application Support/local.niomate.tauri-poc exists=false), but packaged .app paths, Electron userData and any migration rehearsal are still absent. No executed evidence. |
| F8 | 移除 Electron GPU workaround；WebKit 渲染一致性（地图、图表、canvas、透明、拖拽区域）与崩溃恢复；无 GPU 崩溃；视觉冒烟；拖拽区域无需改 `src/desktop.css`；记录崩溃/重启策略。 | **FAIL** | FAIL — DEFERRED: (Phase 5) WebKit rendering parity for maps/charts/canvas/transparency/drag regions and crash recovery not tested in POC: only synthetic canvas 64x64 + 5 drag events (origin-http) and panel vibrancy screenshot exist; no Leaflet/chart rendering, drag-region CSS parity, GPU crash or relaunch policy. Disposition: deferred per desktop-spec §8 G8 / §9 (plan §7.1 notes the GPU workaround is Electron-specific). Sources: evidence/logs/origin-http.stdout.json, tray.stdout.json. |

### 决策行（D1 / D2 / D4 / D5）

| ID | 验证项 | 状态 | 证据（`results.json` / evidence） |
|---|---|---|---|
| D1 | 根据 Phase 2 证据决定 WKWebView vs Chromium sidecar；ADR 记录 G1–G4 与 S1–S4 的 PASS/FAIL；任一登录/续期/Black-Box FAIL → sidecar；若 sidecar 预算/签名 FAIL → Electron helper 或替代；不为“纯 Tauri”牺牲登录可靠性。 | **PENDING_USER** | PENDING_USER — decision not made; ADR 0008 and ADR 0010 are Status: Proposed (ADR 0008 refreshed on 2026-12-24 with the current matrix and explicit PASS/FAIL inputs for G1-G4 and S1-S4). Live login/renewal/Black-Box gates require a real NIO account (P1-P5, A1-A4, L2/L7 real parts, R1, R6 real sub-item, R9); automated inputs: G1 not fully PASS (L1/L3/L5/L8/L9 PASS; L4/L6 FAIL; L2/L7 PENDING_USER); G2/G3: P6 PASS, P1-P5/A1-A4 PENDING_USER, A5/A6/A7 FAIL (unimplemented); G4: R2/R5/R10 PASS, R3/R4/R6/R7/R8 FAIL (unimplemented parts; R6 has controller-level renewal_change), R1/R9 PENDING_USER (R9 retrieval route executable via debug POC_HOLD_OPEN=1, REPORT §6.8; real injection login still pending); sidecar S1/S2 FAIL (budget), S3 PASS (signing layout; spctl rc 3, hardened-runtime ad-hoc launch FAIL, notarization UNKNOWN), S4 FAIL (no provider; real acceptance untested), S5 FAIL. Note: S3 is PASS, not a budget FAIL. D1 remains PENDING_USER until interactive gates complete and ADR 0008 is decided (user-executable per REPORT §6.4-§6.8/§6.11). Sources: docs/adr/0008-d1-desktop-login.md, docs/adr/0010-d1-chromium-sidecar-budget.md, evidence/verification/sidecar-budget-rerun.json. |
| D2 | 决定本地 HTTP 同源 vs 自定义协议；ADR 对比 O1/O3/O5；本地 HTTP 默认；capability 与端口回退策略记录；精确 remote origin（无 wildcard）。 | **FAIL** | FAIL — ADR 0009 (Proposed, refreshed) records the comparison and exact-origin target, but no decision is accepted and capability still uses wildcard http://127.0.0.1:* instead of exact remote origin (capabilities/app.json; origin-http capability); O1/O5 comparison is partial (no Leaflet/dnd-kit/cookies/CSP). Local HTTP default verified on preferred port 17659 (O3: origin-http 9/9, tray 28/28), busy-port fallback 63737 (origin-http 9/9, used_preferred=false) and forced fallback port 62604 (9/9); exact-origin runtime capability still not implemented (documented in README §5 and ADR 0009). Sources: evidence/logs/origin-http.stdout.json (capability), evidence/logs/origin-http-busy-fallback.stdout.json, evidence/logs/origin-custom.stdout.json, docs/adr/0009-d2-desktop-origin.md (Proposed). |
| D4 | 平台范围与发布/签名方式：仅 macOS；productName `NIO Mate`；category utilities；ad-hoc 稳定 designated requirement 或 Developer ID + 公证；自动更新延后；签名构建可验证（`codesign --verify --deep --strict`）；记录决策与公证状态。 | **FAIL** | FAIL — ADR 0011 (Proposed, refreshed) drafted; decision not made. Current gap: no .app bundle/signing/notarization: plain cargo binaries (debug 33,378,512 B, release 13,977,328 B; mtime 2026-12-24T21:13:40Z / 21:13:55Z = 2026-12-25 05:13 local; rustc/cargo 1.100.1), tauri.conf.json bundle.active=false, productName 'NIO Mate Tauri POC', PNG-only icons, no Info.plist/.icns/codesign/notarization. ADR 0011 content: macOS-only (arm64 first), minimum macOS 14.0; productName 'NIO Mate'; category public.app-category.utilities; identifier local.niomate.app; recommends NOT setting LSUIElement=true; ad-hoc stable designated requirement '=designated => identifier "local.niomate.app"' for local/self-built (spctl rc 3; hardened-runtime ad-hoc launch fails) or Developer ID + inside-out signing + hardened runtime + notarization/stapling for distribution; D12 auto-update explicitly deferred to Phase 5; sidecar resources as Tauri resources (not externalBin); pending gate G-D4. ADR 0011 binary sizes refreshed to the current binaries. Sources: docs/adr/0011-d4-macos-release-packaging.md (Proposed), evidence/cargo-build.log, evidence/cargo-release-build.log, tauri.conf.json. |
| D5 | 验证 identifier `local.niomate.app` 与实际 Tauri userData 路径；固定 store UUID；迁移计划；无双重写入；签名 app 中 bundle identifier 验证；记录 dev 与打包 userData 路径；F7 迁移演练通过；Electron/Tauri 写守卫文档化。 | **FAIL** | FAIL — ADR 0012 (Proposed, refreshed) drafted; decision not made. POC identifier is local.niomate.tauri-poc (not local.niomate.app); runtime read-only identity_paths (ui-commands 10/10; evidence/logs/ui-commands.stdout.json): package/get_status resolves via tauri::path::PathResolver for the unbundled dev binary — identifier local.niomate.tauri-poc, product_name 'NIO Mate Tauri POC', build_profile debug, is_dev true, bundled_app false, executable_name nio-mate-tauri-poc; app_data_dir = app_local_data_dir = app_config_dir = ~/Library/Application Support/local.niomate.tauri-poc (exists=false; nothing created), app_cache_dir = ~/Library/Caches/local.niomate.tauri-poc (exists=false), app_log_dir = ~/Library/Logs/local.niomate.tauri-poc (exists=false); WKWebView store root ~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore exists with stores A/B, root under the identifier ~/Library/WebKit/local.niomate.tauri-poc/WebsiteDataStore does not exist. Still unmeasured/unimplemented (acceptance unmet): packaged .app CFBundleIdentifier/app_data_dir/WKWebView root, final identifier local.niomate.app, Electron userData (candidates ~/Library/Application Support/nio-mate/ or ~/Library/Application Support/NIO Mate/; only legacy nio-dash-plus observed), F7 staged migration, dual-write guard (ADR 0012 documents design only). ADR 0012 content: recommends final identifier local.niomate.app (POC identifier is coexistence-only), path table, fixed store UUIDs A/B, WKWebView store vs Electron Partitions not shared (one re-login or token injection), staged migration transaction and coexistence single-writer guard deferred to Phase 5, pending gate G-D5. Fixed store UUIDs verified (cargo test fixed_store_identifiers_are_frozen). Sources: docs/adr/0012-d5-identifier-datadir-migration.md (Proposed), evidence/logs/ui-commands.stdout.json, tauri.conf.json, README.md §4/§6, evidence/cargo-test.log. |

---

## 5. Sidecar 预算数字 vs 提议阈值

来源：`notes/sidecar-budget.md`（首测，2026-12-24）、`evidence/sidecar-budget.json`、`evidence/verification/sidecar-budget-rerun.json`（重测，2026-12-24T06:56Z，`POC_SIDECAR_EVIDENCE`）、`results.json.commands` 中的 sidecar 重测行。单位为十进制 MB（1,000,000 bytes）；MiB 在括号内标注；RSS 为 `ps -o rss=` 按进程树求和（含 Node）。

| 指标 | 提议阈值 | 实测（重测值；首测见注） | 结论 |
|---|---:|---|---|
| 未压缩 payload — 默认 `playwright-core install chromium`（官方 Node + `playwright-core` + Chromium + headless shell + ffmpeg） | ≤ 600 MB | **684.11 MB**（652.41 MiB） | **FAIL**（MiB 亦 FAIL） |
| 未压缩 payload — trimmed Chromium-only（官方 Node + `playwright-core` + Chromium + ffmpeg，无 headless shell） | ≤ 600 MB | **484.49 MB**（462.05 MiB） | **PASS**（有条件：须省略 headless shell 并强制 `executablePath`） |
| 未压缩 payload — headless-shell-only（参考） | ≤ 600 MB | 327.82 MB（312.63 MiB） | PASS（但不能显示可见登录窗口） |
| 未压缩 payload — Homebrew 动态 Node closure + full default | ≤ 600 MB | 627.39 MB（598.33 MiB） | FAIL（MB）/ PASS（MiB）——单位敏感；且 Homebrew Node 需重定位 |
| 压缩 zip — full default payload | ≤ 250 MB | **297.19 MB**（283.43 MiB） | **FAIL**（MiB 亦 FAIL） |
| 压缩 zip — trimmed Chromium-only payload | ≤ 250 MB | **206.63 MB**（197.06 MiB） | **PASS**（有条件） |
| 上游下载归档（Chrome for Testing + headless shell + ffmpeg + Node tarball） | ≤ 250 MB | 325.39 MB（310.32 MiB） | FAIL |
| Idle RSS — full Chromium sidecar 总计（offscreen-headed，Node + 浏览器树） | ≤ 300 MB | **903.87 MB**（862.0 MiB；浏览器树 770.79 MB；首测 900.87 MB） | **FAIL**（约 3× 阈值） |
| Idle RSS — headless-shell sidecar 总计（Playwright 默认 headless） | ≤ 300 MB | **389.55 MB**（首测；重测 390.07 MB；浏览器树 256.44 MB PASS） | **FAIL**（总计）；不能显示可见登录窗口 |
| Idle RSS — 其他 full-Chromium 模式（headless-full / headless-new / offscreen-gpu / resigned） | ≤ 300 MB | 906.79–915.03 MB（首测 909.79–916.47 MB） | **FAIL** |
| 加载 RSS — full Chromium sidecar 总计 | ≤ 450 MB | **959.3 MB**（offscreen-headed；首测 958.86 MB）；其他模式 941.87–972.96 MB | **FAIL** |
| 加载 RSS — headless-shell sidecar 总计 | ≤ 450 MB | 436.0 MB（首测；重测 436.32 MB） | PASS（但不能显示可见登录窗口） |
| 物理 footprint（`footprint -p`，参考，非阈值指标） | — | full Chromium idle 305–321 MiB（空页；重测 offscreen 308.0 MiB，launch 后约 212 MiB）；loaded 329.4–342.1 MiB | 仅参考；说明 RSS 求和重复计入共享 framework 页 |
| 启动时间（`chromium.launch()` resolve） | ≤ 5,000 ms | 热启动 245.6–700.9 ms（首测 257–826 ms）；冷启动 resigned-headless-full 2,893.1 ms（首测 2,046–2,377 ms） | **PASS** |
| 页面就绪（`goto` → JS/canvas） | ≤ 2,000 ms | 73.8–171.3 ms（首测 83–165 ms） | **PASS** |
| Ad-hoc 嵌套优先 `codesign` + `codesign --verify --deep --strict` | 必须通过 | 13 项（4 dylibs、3 loose helpers、4 helper apps、framework、main app）签名；verify rc 0 | **PASS**（`spctl` rc 3 拒绝，符合 ad-hoc 预期） |
| Ad-hoc + hardened runtime（`--options runtime`）启动 | 必须启动 | verify rc 0，**启动失败**（library validation，非平台 Team ID 不同） | **FAIL**（需 Developer ID 匹配 Team ID） |
| 稳定 designated requirement（`=designated => identifier "local.niomate.app"`） | 本地稳定身份 | verify rc 0；`spctl` 仍 rc 3 | 本地 PASS；分发需 Developer ID + 公证 |
| 公证 / Gatekeeper 分发验收 | 发布必需 | **未测**（本机无 Developer ID Application 证书；`notarytool` 未运行） | **UNKNOWN** |
| 纯 Node 复用 `scripts/nio-login.ts` / `scripts/mystery-box-blackbox.ts`（tsx） | 必须可导入 | 两者导入并运行，检查通过；本地页面 Playwright Black-Box 返回 26 字符（重测 2296 ms；首测 1428 ms；**非服务端接受**） | **PASS（tsx）** |
| 纯 Node 复用（Node 22.24 原生 type-stripping） | — | 两者失败（`ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX`、`ERR_MODULE_NOT_FOUND`） | **FAIL** |
| 纯 Node 复用 `electron/nio-account.ts` | — | 静态 `import "electron"`；无法导入 | **FAIL** |
| 真实 NIO 登录 / 续期 / 同盾 Black-Box 服务端接受度 | 实时闸门 | 未执行（sidecar 无 `BrowserLoginProvider`，S4 已记 FAIL；WKWebView 侧真实闸门为 PENDING_USER，见 §6） | **未执行 / S4 FAIL** |

**预算闸门结论：按当前书面阈值 FAIL。** 体积预算只有在省略 199.61 MB headless shell 并强制 full Chrome `executablePath` 时（484.49 MB / 206.63 MB）才通过；默认 Playwright 安装两种体积预算均失败。300 MB idle RSS 预算在要求的 `ps -o rss=` 求和口径下对所有 full-Chromium 模式失败（约 901–916 MB sidecar 总计），headless-shell 总计（约 390 MB）也失败；物理 footprint 明显更低（空页 305–321 MiB，创建页面前约 212 MiB，加载 329–342 MiB），但仍略高于 300 MiB 一旦有页面存在。真实 NIO 验收未执行：sidecar 无 `BrowserLoginProvider`，S4 记 FAIL；WKWebView 侧真实闸门为 PENDING_USER（见 §6）。ADR 0010（sidecar 预算）为 Proposed，阈值/口径待裁决；其“真实 NIO 登录/续期/同盾 Black-Box 服务端接受度”行已与矩阵对齐为 S4 FAIL（无法执行），不再是 PENDING_USER。原始证据 `evidence/verification/sidecar-budget-rerun.json`（及首测 `evidence/sidecar-budget.json`）中的 `acceptance` / `budget.overall.realNioAcceptance` 字段已由测量脚本的 `PENDING_USER` 标注为 **FAIL (S4)**：新增 `acceptance_annotation` 记录原脚本值、原因（无 `BrowserLoginProvider`，S5 FAIL，不可执行）与“原始测量未改动”，避免 raw evidence 与矩阵矛盾。另：重测与首测 payload/zip 大小、bundle 大小、codesign 结果与逐模式 pass/fail 一致，RSS 变化约 1%。

**补充事实**：Playwright 1.60.0 `headless:true` 无 `executablePath` 时使用 `chromium-headless-shell`（199.61 MB）；full Chrome 需显式 `executablePath`。Chrome for Testing 148.0.7778.96 上游为 adhoc/linker-signed，`codesign --verify --deep --strict` rc 1，必须嵌套优先重签。full Chrome 进程树为 6 进程（browser-main + 2 renderers + 2 utilities + GPU），headless shell 为 4 进程。所有成功 launch 模式 `orphanPidsAfterClose=[]`。`--window-position=-3000,-3000` 可执行页面，但未验证在 Dock/Mission Control/Cmd-Tab 中不可见或永不聚焦。`apps/session/browser.ts` 硬编码 `/usr/bin/chromium`、Xvfb/x11vnc、`process.send`，macOS sidecar 需原生 headed/offscreen 窗口与不同传输（长度前缀 stdio 或本地 Unix socket）；`scripts/mystery-box-blackbox.ts` 在 `NIO_CHROMIUM_PATH` 未设时回退系统 Chrome `channel: "chrome"`。

---

## 6. 用户必须执行的交互式 NIO 登录测试步骤

本节覆盖**仍需真实 NIO 账号或人工操作才能关闭**的 PENDING_USER 行，以及自动测试无法替代的人工子项。**在完成并保存脱敏证据前，不要将任何 PENDING_USER 行改为 PASS。** 状态基线为 `evidence/results.json`（`generated_at_utc: 2026-12-25T00:28:07Z`）；若对账/重跑后 `results.json` 与本节行状态不同，以最新 `results.json` 为准，并只把仍可由用户执行的行纳入本清单。已确认无法由真实账号关闭的行见 §6.11，**有意不列入交互清单**。

### 6.0 前置条件、隐私与记录规则

- **机器与网络**：macOS 14.0+（本机 macOS 27.0，arm64）；可访问 `https://www.nio.cn/` 及其第三方域（网易验证码、同盾等）。准备**两个真实 NIO 账号**（账号 A、账号 B）、可接收短信的手机号（A1），以及密码（A2）。T2 视觉子项另需可创建全屏 App / 多个 Space 的桌面会话。
- **工作树约束**：只在 `/Users/kale/NIO-Mate-poc`（分支 `feat/tauri-poc`）操作；**不得修改 `/Users/kale/NIO-Mate` 或 `/Users/kale/NIO-Dash`；不得执行 `git commit` / `push` / `checkout` / `stash`**。交互测试只写 `poc/tauri-poc/evidence/interactive/`（自建目录）与 `/tmp` 临时文件，不覆盖既有 `evidence/*.json`。
- **二进制选择**：需要 Safari Web Inspector 观察网络/控制台/完整 Cookie 或执行 R9 完整 token 检索时，必须使用 **debug 二进制**（`cargo build`；见 §6.2、§6.8），并在检索/注入观察时同时设置 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1`（见 §6.8）。release 二进制（`cargo build --release --features custom-protocol`）没有 Web Inspector，且两个 debug-only 环境变量均被编译期忽略；仅用于不需要 Inspector 的功能检查。
- **脱敏（强制）**：
  - **绝不**把完整 token、完整 cookie 值、密码、短信验证码、手机号、二维码、账号头像/昵称或真实 `user_id` 写入聊天、文件、日志、截图、提交或终端回显。
  - 控制 UI **只对 `nio-account-info` 脱敏**（值显示为 `[redacted: N chars, sha256:<16位>]`；`parsed login` 的 token 显示为 `xxxx…[redacted:N chars]`）。**其他 cookie（含 NIO 站点可能写入的会话/跟踪 cookie）在控制 UI 与 `get_status` 中仍是明文**，截图/摘录前必须遮挡或不要截该列。
  - `get_status` 的 `requests[].cookie` 字段包含本地服务器收到的原始 Cookie 头（合成 `poc_*` 值）；不要原样保存 `get_status` JSON。
  - Web Inspector 的 Storage/Network 会显示完整 Cookie 值和请求头；**不要截图、复制到文件或保存 HAR**。仅 R9 需要把完整值临时放入剪贴板解码 token，按 §6.8 操作并清空剪贴板。
  - 证据只记录：cookie 名称/域/路径/HttpOnly/Secure/SameSite/到期时间、值的**长度 + SHA-256 前缀**、POC 的 token 脱敏串（或仅长度）、脱敏后的 user id、错误原文、域清单、UA 字符串、观察方法。截图先存 `/tmp`，裁剪/涂黑个人信息后再移入 `evidence/interactive/screenshots/`，并删除未脱敏原图。
- **证据目录与字段**：建议 `evidence/interactive/` 下按步骤保存 `startup.md`、`login-a.md`、`login-b.md`、`renew.md`、`persist.md`、`inject.md`、`clear.md`、`t2-fullscreen.md`、`d1-summary.md`，截图放 `evidence/interactive/screenshots/`（全部脱敏）。每份记录至少包含：行 ID、日期时间、macOS/arch、Tauri/wry 版本、WebKit 版本、二进制类型（debug/release）、实际端口与是否回退、Store UUID、账号 A/B、结果（PASS/FAIL/PENDING）、观察方法（Web Inspector / 控制 UI / `nio-probe` / `openssl` 等）、错误原文、截图文件名。
- **诚实记录**：未观察到的项写“未验证”，不要推断 PASS；失败时记录**精确原文**（页面提示、控制 UI 的 `error` 字段、服务端返回），不要改写成“失败”。

### 6.1 构建、启动、定位控制 UI 与状态隔离

1. **构建并启动 debug 应用**：
   ```bash
   cd /Users/kale/NIO-Mate-poc/poc/tauri-poc
   cargo build
   ls -l target/debug/nio-mate-tauri-poc
   ./target/debug/nio-mate-tauri-poc
   ```
   （若源码在对账期间被修改，先重新 `cargo build`；release 构建为 `cargo build --release --features custom-protocol`，仅在不需 Inspector 时使用。）
2. **定位控制 UI URL（含端口回退）**：
   - 首选端口 `127.0.0.1:17659`；若被占用或设置 `POC_FORCE_PORT_FALLBACK=1`，自动回退到 OS 分配的随机端口（`src/server.rs`、`src/commands.rs`）。忙端口回退已由 dummy listener 运行验证（§4 O3）：占用 17659 时未设 env 会绑定随机端口并记录 `used_preferred=false`。
   - 启动 stderr 打印：`[poc] local server on http://127.0.0.1:<port> (preferred 17659: used_preferred=<true|false>)`；随后 `[tray] tray+panel ready: ...`。
   - 控制 UI 顶部显示 `Main window origin` 与 `server port`；`App & data-store info` 卡片显示 `server port: <port> (preferred 17659, used preferred: <bool>)`。
   - 终端也可查：
     ```bash
     lsof -nP -iTCP:17659 -sTCP:LISTEN
     pgrep -fl 'nio-mate-tauri-poc'
     lsof -nP -iTCP -sTCP:LISTEN -a -p "$(pgrep -f 'target/debug/nio-mate-tauri-poc' | head -1)"
     ```
     若有多个 POC 进程，先用 `pgrep -fl` 确认本次交互进程 PID；使用 release 二进制时把 `debug` 替换为 `release`。
     **端口模式按启动时实际状态记录**：先运行上面的 `lsof -nP -iTCP:17659 -sTCP:LISTEN`。若输出显示有进程监听 127.0.0.1:17659，默认启动会回退到 OS 分配的随机端口，记录实际端口与 `used_preferred=false`（此时若想验证首选端口路径，可先停止占用 17659 的进程；不要修改 NIO-Dash 仓库）；若 `lsof` 无输出（exit 1，本机 round-3/round-4 验证时即为空闲），默认启动绑定 17659，记录 `used_preferred=true`。不要假定端口一定被占用，也不要记录不存在的占用进程。
   - 强制回退验证：`POC_FORCE_PORT_FALLBACK=1 ./target/debug/nio-mate-tauri-poc`。
3. **基线自检**：`Origin self-test (main window)` 卡片应显示 PASS ping / relative fetch / canvas / drag；记录端口、是否回退、app info。
4. **退出**：优先用菜单栏托盘菜单 **Quit**（`app.exit(0)`）；也可 `kill -TERM <pid>`。只关闭主窗口可能不会退出（隐藏的 `panel` 窗口仍在）。
5. **隔离/清空状态（两次运行之间）**：
   - **应用内（推荐）**：先 `Cancel active` 结束活动登录窗口，等待约 2–3 s（WebKit 自定义 store 销毁后会异步重载 cookie，`getAllCookies` 可能瞬时为空，见 `README.md` §10），再点 `Clear A` 或 `Clear B`。状态应显示 `cleared store A: N records, M cookies deleted, 0 remaining`；cookie 表显示 `0 cookies · website data records: 0`。`Clear` 同时清除该账号内存中的可续期登录（之后 `Renew … (hidden)` 会报 `没有可续期的会话：请先登录该账号或注入测试 token`）。`Captured logins` 的“Last outcome/history”不会被清空，判断清空结果以 cookie 表/状态消息为准。
   - **完全重置（应用退出后）**：只删除 POC 自己的两个 store 目录（固定 UUID；下次登录自动重建）：
     ```bash
     rm -rf ~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/79792360-8720-5926-ae16-02009e82ee7a \
            ~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/2b95be6d-e324-5849-a95d-f0608c4c837b
     # 仅当需要同时重置默认 store/缓存时（可选）：
     rm -rf ~/Library/WebKit/nio-mate-tauri-poc/WebsiteData \
            ~/Library/Caches/nio-mate-tauri-poc/WebKit
     ```
     **不要在应用运行时删除**（WebKit 可能把旧 cookie 刷回）；不要删除其他应用的目录。POC 没有 Electron 式 `nio-session.enc` 会话文件；内存中的完整 token 在退出后丢失，但上述 store 中的 cookie 会持久化。
   - 单账号重置只清对应 UUID 目录或 UI 的 `Clear A`/`Clear B`。

### 6.2 观察登录 WKWebView：Web Inspector 可用性与降级方法

#### 6.2.1 POC 实际提供的能力（已核查源码）

- 控制 UI（`src/control_ui.html`）**提供**：`Origin self-test`；`Captured logins`（method/error/elapsed_ms/user_id/expires/脱敏 token）；`Page load diagnostics & counters`（`nav_allowed`/`nav_blocked`/`new_window_denied`/`download_denied`/`permission_denied`、`last_blocked_url`、`page_loads` 的 `started`/`finished` 事件）；`Store A/B cookies` 表（name、value、domain、path、expires、secure、httpOnly、sameSite、session、parsed login）；`App & data-store info`；`Server request log (latest 25)`（仅本地服务器请求，不是登录 WKWebView 的网络日志）。
- 控制 UI **不提供**：登录 WKWebView 的网络请求/第三方域日志、Console 错误捕获、TLS/证书视图、UA/UA-CH 视图、完整 `nio-account-info` 值（始终脱敏；其他 cookie 值在控制 UI 中为明文，见 §6.0）。POC 没有在 `src/commands.rs`、`build.rs` 中注册 `open_devtools` 命令或界面按钮；但 `src/login.rs` 的 `build_login_window` 含一个 **debug-only 诊断钩子**：环境变量 `POC_OPEN_DEVTOOLS=1` 且该登录窗口为可见交互窗口（`visible_and_focused()` = `show && !hidden`）时调用 `window.open_devtools()`（release 构建无 devtools 代码路径；隐藏续期/隐藏 autotest 窗口即使设置变量也不会打开；不新增 capability、shim 或初始化脚本，不改变 ACL/导航守卫）。该钩子已由 `POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=login-capture` 运行时验证（`visible_login_window.devtools_open=true`，未设变量为 false；见 `evidence/verification/logs/devtools-hook-check.stdout.json`，round-4 刷新 12/12、仍自动关闭 65.2 ms）。
- round 4 另加一个 **debug-only 保持窗口打开钩子** `POC_HOLD_OPEN=1`：同一可见交互窗口在控制器捕获 `nio-account-info` 后保持打开（`capture_held=true`），窗口与 Inspector 一起保留，直到用户关闭窗口或点击 **Cancel active**（该关闭以 `cookie-change` `ok=true` 完成）；门控 `hold_open_requested` = `visible_and_focused() && env == "1"`，release 编译期移除，隐藏续期/隐藏 autotest 窗口不受影响；不新增 capability、shim 或初始化脚本。已由 `POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=hold-open-check` 运行时验证（debug 6/6，release 3/3；见 `evidence/verification/logs/hold-open-check.stdout.json`、`release-hold-open-check.stdout.json`）。
- 登录窗口不注入任何初始化脚本/shim；在 Console 中应看到 `window.nioAccount`/`window.nioTray`/`window.__TAURI__` 为 `undefined`，`window.__TAURI_INTERNALS__` 虽存在但 `invoke('ping')` 被 ACL 拒绝（`ping not allowed on window "login-a"`）。**不得**为诊断给登录窗口添加 capability 或放宽导航守卫。

#### 6.2.2 Web Inspector / `open_devtools` / `isInspectable` 可用性

- **debug 构建可检查（已由运行时探针验证）**：`tauri-runtime-wry 2.14.0` 在 `debug_assertions` 下对未显式设置 `devtools` 的 webview 调用 `with_devtools(true)`（`src/lib.rs` 约 4966 行）；`wry 0.58.2` 在 macOS 13.3+ 调用 `WKWebView.setInspectable(true)` 并设置私有 `developerExtrasEnabled`（`src/wkwebview/mod.rs` 约 608–620 行）。该逻辑适用于所有 webview，包括 `login-a`/`login-b`。运行时读回：`cookie-js-http`（debug）`is_inspectable=true`；`login-capture` 可见窗口 `is_inspectable=true`。POC 的 `POC_OPEN_DEVTOOLS=1` 钩子（仅可见交互窗口）可直接打开原生 Web Inspector：`POC_OPEN_DEVTOOLS=1 POC_AUTOTEST=login-capture` 的 `visible_login_window.devtools_open=true`（未设变量为 false；`evidence/verification/logs/devtools-hook-check.stdout.json`，round-4 刷新 12/12）。**注意**：不设置 `POC_HOLD_OPEN=1` 时，窗口在捕获 cookie 后约 250 ms 内自动关闭，Inspector 也随之关闭，因此无法在自动关闭后读取完整 cookie；需要检索/观察时使用 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1`（见 §6.8；`hold-open-check` debug 6/6、release 3/3，隐藏续期窗口不会被保持打开）。debug 下右键菜单可能因 `developerExtrasEnabled` 出现 Inspect Element（POC 未验证，不保证）。
- **release 构建不可检查**：未启用 `devtools` feature 时 `tauri-runtime-wry` 不调用 `with_devtools`，`wry` 默认 `devtools: false`（`#[cfg(not(debug_assertions))]`），不会调用 `setInspectable(true)`。POC 的 `Cargo.toml` 仅定义 `custom-protocol` feature，未启用 `devtools`。运行时读回：release `cookie-js-http` `is_inspectable=false`。因此 Safari Develop 无法附加到 release 二进制。
- **Safari Web Inspector 操作步骤（debug 二进制）**：
  1. 确认本机 Safari 已安装（本机 27.0，WebKit 22625.1.29.11.27）。在 Safari → 设置（Settings）→ 高级（Advanced）中勾选 **“Show features for web developer tools”**（中文界面为“显示网页开发者功能”；旧版本为“Show Develop menu in menu bar”/“在菜单栏中显示‘开发’菜单”）。
  2. 启动 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1 ./target/debug/nio-mate-tauri-poc`，在控制 UI 点击 **Login A**：可见交互登录窗口会通过内置的 debug-only 钩子自动打开原生 Web Inspector 窗口（无需改码；隐藏续期窗口不会打开），并在捕获 `nio-account-info` 后保持窗口与 Inspector 打开（active 行 `cookie captured — close window to finalize`；手动关闭时完成登录）。若只设置 `POC_OPEN_DEVTOOLS=1` 而不设置 `POC_HOLD_OPEN=1`，窗口仍会在约 250 ms 内自动关闭，无法在自动关闭后读取完整 cookie。若不使用内置钩子，可在 Safari 菜单栏 **Develop** 中查找该 WKWebView（Safari Develop 菜单附加**未做运行时验证**；不同 Safari 版本分组名称不同，可能按进程名 `nio-mate-tauri-poc`、页面标题 `蔚来官网登录 · www.nio.cn` 或 `NIO蔚来汽车官方网站` 列出）。
  3. 在 Web Inspector 中按 §6.2.3 使用 Network / Console / Storage 标签；不要截图或保存完整值/请求头。
  4. 若 Inspector 窗口未出现且 Develop 菜单也**未列出**该 WKWebView：先确认是 debug 二进制、变量为 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 且点击的是 **Login A**（可见交互窗口；隐藏续期不会打开 Inspector，也不会被保持打开）；仍不可用时使用下方降级方案并如实标注未观察项。无需再手工改码（历史手工补丁已由内置钩子取代；如作为最后手段使用，仅限 debug、不要进入 release，且不得改变 ACL/导航守卫）。
  5. **注意（T5）**：debug 构建可打开 Inspector；打开 DevTools 后，面板在失焦时仍会按 `Focused(false)` 隐藏（DevTools-open 例外未实现，T5 FAIL）；登录窗口没有失焦隐藏路径，切换焦点时会保持可见（便于使用 Web Inspector）。做面板观察时不要依赖面板保持可见。
- **降级方案（无需 Inspector，或 Inspector 不可用时）**：
  - **控制 UI**：读取 cookie 属性（值脱敏）、`Captured logins`、页面加载事件/计数器、`last_blocked_url`、app info、本地服务器请求日志。可观察导航被拦截、popup 被拒绝、登录窗口是否在 ~250 ms 内关闭、隐藏续期结果。
  - **`POC_AUTOTEST=nio-probe`（仅首页，无账号）**：在独立进程运行（先停止交互应用；不要写入既有 `evidence/nio-probe.json`）：
    ```bash
    mkdir -p evidence/interactive/autotest
    POC_AUTOTEST=nio-probe POC_EVIDENCE_DIR="$PWD/evidence/interactive/autotest" \
      ./target/debug/nio-mate-tauri-poc \
      > evidence/interactive/autotest/nio-probe.stdout.json \
      2> evidence/interactive/autotest/nio-probe.stderr.log
    ```
    已有基线输出包括：`status: LOADED`、标题 `NIO蔚来汽车官方网站`、207 个资源、18 个资源域、`fm.js` 与 `web3_8/profile.json` 请求、UA、`no_ipc_probe`。**限制**：只加载首页，不覆盖交互登录流程、Console 错误、TLS 校验和完整 cookie 值；`about:blank` 会被导航守卫记为 `nav_blocked`（正常现象）；该证据含同盾 `profile.json` 的查询载荷，**不要整段复制到交互报告**，只记录 host/path/状态。
  - **TLS/证书**：见 §6.3 的 `openssl`/`curl` 命令；逐域记录验证结果。登录窗口内若出现证书错误/弹窗，记录原文与截图。
  - **网络域（无 Inspector 时的近似）**：可用 `sudo tcpdump -n -i "$(route -n get default | awk '/interface:/{print $2}')" -s 0 -A 'tcp port 443'` 观察 TLS SNI 域名（macOS 的 tcpdump 没有 `any` 接口；只含域名，不含路径/状态/请求头，且可能受 QUIC/UDP 443 影响），或 `lsof -nP -iTCP -sTCP:ESTABLISHED -p <pid>` 看远端地址；这**不能替代** Web Inspector Network，无法证明请求头/响应/Black-Box 载荷。证据中必须注明观察方法。
  - **Console 错误**：POC 无 Console 捕获；只有 Web Inspector Console 能获取完整 JS/CSP/不支持 API 错误。无 Inspector 时只能记录页面可见错误与截图，并在 P4 中标注“Console 部分未验证”。
  - **UA/UA-CH**：无 Inspector 时可用 `nio-probe` 的 `page_diagnostics.userAgent`（首页）与 `cookie-js-http` 的 `echoCookie.user_agent`（本地页）；交互登录窗口的 UA 只能由 Inspector Console（`navigator.userAgent`、`navigator.userAgentData`、`navigator.platform`、`navigator.vendor`）或 Network 请求头（`User-Agent`、`sec-ch-ua*`）读取。WebKit 预期无 UA-CH（`navigator.userAgentData` 为 `undefined`，无 `sec-ch-ua` 头）；以实际观察为准并记录。
  - **完整 cookie 值**：只有 Web Inspector Storage → Cookies 能显示（包括 HttpOnly cookie 的值）；`document.cookie` 看不到 HttpOnly cookie；控制 UI/`get_status` 永远只给 `nio-account-info` 的脱敏值。读取前必须用 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 启动 debug 二进制保持窗口打开（见 §6.8），否则窗口会在约 250 ms 内自动关闭。直接解析 `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<uuid>/Cookies/Cookies.binarycookies` 会把敏感值带入终端/文件，**不推荐**，如需使用必须只在内存中处理、不落盘、不截图。

#### 6.2.3 各类观察的精确方法

| 观察项 | 首选（debug Web Inspector） | 降级/无 Inspector | 记录内容 |
|---|---|---|---|
| 网络请求 / 第三方域 / `app.nio.com` | Network 标签，从页面加载起记录；按域名过滤；查看请求 URL（去掉 query）、状态、失败请求、发起者 | `nio-probe`（仅首页 18 域基线）；`tcpdump` SNI 近似（仅域名） | 完整域名清单、是否出现 `app.nio.com`、必需资源是否被阻断、失败 URL/状态；不要记录完整 query |
| 网易验证码 / 同盾 `fm.js`、`profile.json` | Network 过滤 `cstaticdun.126.net`、`c.dun.163.com`、`ir-sdk.dun.163.com`、`necaptcha.nosdn.127.net`、`palm.nio.com`；记录 host/path、状态、是否加载 | `nio-probe` 已显示首页加载 `load.min.js`、`ir.2.0.13.min.js`、captcha jpg、`fm.js`、`web3_8/profile.json`；交互流程仍需人工观察页面 | 脚本/图片/接口是否加载、是否完成、是否被服务端拒绝；**不要**记录 `profile.json` 的完整 query 或 `captcha_id`/`ticket` 敏感值 |
| Console 错误 / CSP / 不支持 API | Console 标签，记录错误原文、来源 URL、行号；检查 iframe/localStorage/IndexedDB | 无 POC 捕获；仅记录页面可见错误 + 截图，标注未验证 | 精确错误文本、是否致命、是否 CSP/不支持 API、storage 是否可用 |
| TLS / 证书 | 观察登录窗口是否出现证书错误/弹窗；Network 失败信息 | 对每个必需域运行 `openssl s_client` / `curl`（§6.3） | 每域 `Verify return code`、是否有证书弹窗/错误原文；POC 无 `.app`/Info.plist，因此无 ATS 例外配置 |
| WebKit UA / UA-CH | Console：`navigator.userAgent`、`typeof navigator.userAgentData`、`navigator.platform`、`navigator.vendor`；Network 请求头看 `User-Agent` 与 `sec-ch-ua*` | `nio-probe` 的 UA（首页） | 精确 UA 字符串、UA-CH 是否存在、服务端是否接受/拒绝（原文） |
| Cookies（`nio-account-info`） | Storage → Cookies → `https://www.nio.cn`/`.nio.cn`：查看 Value（仅 R9 临时使用）、Domain、Path、Expires、HttpOnly、Secure、SameSite | 控制 UI `Store A/B cookies` 表（属性完整，value 脱敏；其他 cookie 值明文需遮挡） | name/domain/path/HttpOnly/Secure/SameSite/expiry/session、值长度 + sha256 前缀、脱敏 parsed login；不记录完整值 |

### 6.3 基线检查（无真实账号）

1. 记录环境与版本（命令已验证）：
   ```bash
   sw_vers
   uname -m
   /usr/bin/plutil -extract CFBundleVersion raw /System/Library/Frameworks/WebKit.framework/Resources/Info.plist
   defaults read /Applications/Safari.app/Contents/Info.plist CFBundleShortVersionString
   ```
   本机基线（2026-12-24）：macOS 27.0（26A428）、arm64、WebKit `22625.1.29.11.27`、Safari 27.0；控制 UI `App & data-store info` 记录 `identifier: local.niomate.tauri-poc`、`tauri: 2.13.1`、`is_dev`（debug=true / release=false）、`data store API: WKWebsiteDataStore.dataStoreForIdentifier: (wry profile_identifier)`、`min macOS for data store: 14.0`。
2. 启动交互应用，确认 `Origin self-test` 4 项 PASS；记录端口、`used_preferred`、Store A UUID `79792360-8720-5926-ae16-02009e82ee7a`、Store B UUID `2b95be6d-e324-5849-a95d-f0608c4c837b`。
3. 可选：运行 §6.2.2 的 `nio-probe`，记录 `status: LOADED`、18 个域（`www.nio.cn`、`cdn-public.nio.com`、`cdn-public-stg.nio.com`、`www.nio.com`、`gateway-front-external.nio.com`、`palm.nio.com`、`sensors.nio.com`、`cstaticdun.126.net`、`c.dun.163.com`、`ir-sdk.dun.163.com`、`necaptcha.nosdn.127.net`、`hm.baidu.com`、`fclog.baidu.com`、`fxgate.baidu.com`、`sp0.baidu.com`、`zz.bdstatic.com`、`script.hotjar.com`、`static.hotjar.com`；首页未出现 `app.nio.com`）、UA `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)`、`no_ipc_probe`（`invokeOk=false`、`nioAccount`/`nioTray`/`__TAURI__` undefined）、`load_finished_event=false`（20 s 内未收到 finished）。
4. TLS 基线（对已观察/必需域逐域执行；本机 2026-12-24T18:20:03Z 复测 8 个域均 `Verify return code: 0 (ok)`、`palm.nio.com/static/fm.js` `http=200 ssl_verify=0`，输出保存于 `evidence/verification/logs/tls-baseline.log`，实际测试仍以当次输出为准）：
   ```bash
   for h in www.nio.cn app.nio.com gateway-front-external.nio.com palm.nio.com \
            cstaticdun.126.net c.dun.163.com ir-sdk.dun.163.com necaptcha.nosdn.127.net; do
     printf '%-32s ' "$h"
     /usr/bin/openssl s_client -connect "$h:443" -servername "$h" -verify_return_error </dev/null 2>&1 \
       | grep -E 'Verify return code|Verification error|verify error' | head -1
   done
   curl -sS -o /dev/null -w 'http=%{http_code} ssl_verify=%{ssl_verify_result}\n' --max-time 15 https://palm.nio.com/static/fm.js
   ```
   证据保存到 `evidence/interactive/startup.md` + 脱敏截图。

### 6.4 登录 A（Login A）：页面加载、短信、密码、验证码、Black-Box

对应：P1、P2、P3、P4、P5、A1、A2、A3、A4、L2（A）。

1. **准备**：确认 Store A 为空（`Clear A`；cookie 表 0 cookies）。点击 **Login A**。预期：可见 1200×825 窗口，标题 `蔚来官网登录 · www.nio.cn`，URL `https://www.nio.cn/`，绑定 Store A（UUID `79792360-8720-5926-ae16-02009e82ee7a`）；控制 UI `activeLogin` 显示 `login-a active: interactive · https://www.nio.cn/ · elapsed … ms · deadline 300000 ms`。登录窗口不注入 shim。
2. **P1 / P4（页面与 JS/CSP/iframe/storage）**：
   - 登录窗口打开的是官网首页 `https://www.nio.cn/`，需按站点实际入口进入登录/短信/密码表单；记录实际入口与 URL（去掉敏感 query）。观察首页与登录组件是否正常渲染；截取登录表单截图（先遮挡手机号/二维码/验证码等）；记录是否有空白页、资源加载失败、致命 JS 错误（原文）、CSP 拦截、不支持 API、iframe/storage 错误；检查 `localStorage`/`sessionStorage`/IndexedDB 是否可用。
   - **PASS**：登录表单可见；必需脚本/XHR 加载；无致命 JS/CSP/不支持 API 错误；验证码/iframe/storage 流程可用。**FAIL**：任一必需资源失败/致命错误，记录原文与截图。
3. **P2（第三方域）**：按 §6.2.3 记录完整域清单（Web Inspector Network；无 Inspector 时注明用 `nio-probe` 首页基线 + 系统观察）。对照 §6.3 的 18 域，特别注意 `app.nio.com` 是否在登录流程出现、是否有新域；确认顶层导航守卫不拦子资源；记录 ATS 配置现状（POC 无 `.app`/Info.plist，无自定义 ATS 例外）。
4. **P3（UA / UA-CH 与服务端接受）**：记录精确 UA 与 UA-CH 缺失情况（POC 登录窗口未设置 `.user_agent(...)`，即 WKWebView 默认 UA；UA-CH 属 WebKit 限制，预期缺失，以实际观察为准）；执行登录后，若成功，记录服务端/页面无 UA/指纹拒绝；若被拒绝，记录页面/接口返回原文并判定是否与 WebKit 指纹/UA/UA-CH 相关。**PASS**：登录被接受；**FAIL**：明确因 UA/指纹/UA-CH 被拒（记录证据）。
5. **P5（TLS/证书）**：观察登录窗口是否有任何证书错误/弹窗；对实际出现的每个必需域运行 §6.3 的 `openssl`/`curl` 并记录；**PASS**：所有必需域 TLS 正常且无证书错误/弹窗；**FAIL**：任一域报错/弹窗，记录原文。
6. **A1（短信登录）**：
   - 输入手机号（不要记录号码），点击获取验证码；观察是否出现网易验证码（A3）；输入短信验证码并提交；记录是否成功、页面跳转/提示、错误文案（记录原文；`desktop-spec.md` §6.3 的原生网关映射文案如 `验证码已过期，请重新获取`、`验证码错误，请重试`、`短信获取次数已达当日上限`、`需要完成安全验证`、`该手机号尚未注册，请先注册蔚来账号` 等仅作对照，WebView 站点可能显示自己的文案，按实际记录）。
   - **PASS**：验证码收到、登录成功并产生有效 `nio-account-info`；**FAIL**：任一步失败，记录阶段与原文。
7. **A3（网易验证码）**：观察 `cstaticdun.126.net` 滑块/拼图是否渲染并可完成；记录 `require_captcha` 流程是否由站点正常处理、是否观察到 `load.min.js`/`ir.*.min.js`/captcha 图片；**不要记录 `captcha_id`/`ticket` 等敏感值**。**PASS**：组件渲染、完成、流程继续；**FAIL**：加载失败/无法完成/被阻断，记录原文与截图。
8. **A4（同盾 Black-Box）**：`palm.nio.com/static/fm.js` 与 `web3_8/profile.json` 由页面 JS 自动加载/生成，无需点击；记录是否观察到请求（host/path、状态），以及登录/相关接口是否因 Black-Box 被服务端拒绝（记录返回原文）。若 Web Inspector 可查看请求体，只记录 Black-Box 字段是否存在/长度，**不记录其值**。**PASS**：脚本加载、Black-Box 非空且登录未被 Black-Box 拒绝；**FAIL**：被拒或脚本失败，记录证据与引擎差异说明。
9. **A2（密码登录）**：另行执行一次（可注销/换窗口/换账号）：输入账号与密码提交；记录成功与否、错误密码文案、密码是否未落盘（POC 无密码存储；检查日志/证据无密码）。**不要截图密码**。**PASS**：成功产生 cookie 且错误密码显示映射/站点错误；**FAIL**：失败，记录原文。
10. **成功判定（L2 / 自动关闭；hold-open 例外）**：默认（未设 `POC_HOLD_OPEN=1` 或 release 构建）站点写入 `nio-account-info` 后，登录窗口应在约 250 ms 轮询周期内**自动关闭**（round-4 `login-capture` 实测 56.6 ms、`window_closed=true`）。若以 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 启动 debug 应用，可见交互窗口在捕获后**保持打开**（`capture_held=true`），active 行显示 `cookie captured — close window to finalize`；手动关闭窗口或点击 **Cancel active** 后同样以 `method: cookie-change`、`ok: true` 完成（实测约 62 ms），`Captured logins` 在关闭后更新；详见 §6.8。控制 UI 记录：
    - `Captured logins` → `Last outcome — account A`：`result: ok`、`method: cookie-change`、`elapsed_ms`、`user_id`（截图/记录时脱敏）、`expires`、`token: xxxx…[redacted:N chars]`；
    - `Store A cookies` 出现 `nio-account-info`：domain（`.nio.cn` 或 `www.nio.cn`）、path `/`、`httpOnly`（按实际）、`secure`、`sameSite`、expiry、`value: [redacted: N chars, sha256:…]`、`parsed login`（user id、expiry、脱敏 token）。记录这些属性（**不要记录完整 value**）。
    - 若窗口未关闭：记录停留在何页面；手动关闭 → `method: closed`、error `已取消登录`；等待 5 分钟 → `method: timeout`、error `官网响应超时，请稍后重试`。注意 Tauri `on_page_load` 无 HTTP 状态码，加载失败表现为超时（`README.md` §6）。
    - 若登录失败：记录失败阶段（页面/验证码/Black-Box/提交/cookie 未出现）与全部可见错误文本，保留脱敏截图；不要反复重试到丢失证据。
11. **证据**：`evidence/interactive/login-a.md` + 脱敏截图/网络与 Console 记录（仅域名/状态/错误原文，不含敏感载荷）。逐项标注 P1–P5、A1–A4、L2 的 PASS/FAIL/PENDING。

### 6.5 登录 B（Login B）与两账号隔离（L2 B、R3 隔离子项）

对应：L2（B）、R3 的**可执行隔离子项**（R3 整体仍不能 PASS，见 §6.11）。

1. 确认 Store A 的 `nio-account-info` 已记录且保留；`Clear B`（不要清 A）。点击 **Login B**。预期：可见 1200×825 窗口，标题 `蔚来官网登录 · www.nio.cn`，绑定 Store B（UUID `2b95be6d-e324-5849-a95d-f0608c4c837b`）。
2. 用**账号 B**完成登录（短信或密码；同样经过验证码/Black-Box）；按 §6.4 记录页面/网络/Console/TLS/UA/Black-Box 观察与登录结果（至少记录登录结果与 cookie 属性；P1–P5/A1–A4 若已在 A 完整记录，B 记录差异与结果）。
3. **隔离检查**：记录 Store A 与 Store B 的 cookie 表：A 的 `nio-account-info` 只在 Store A，B 的只在 Store B；记录两边 cookie 数量/域/路径/属性（值脱敏）。默认 store 不在控制 UI 显示；合成默认 store 隔离由 `cookie-js-http` 自动测试覆盖，交互步骤只记录 UI 可见范围，不臆断默认 store。
4. 记录：`evidence/interactive/login-b.md`；明确写明“**POC 未实现轮换事务**：登录前清空新 store、commit 顺序、`SavedLogin.partition`、失败回滚（R4/R8 相关）均缺失，因此 R3 只能记录‘两账号真实登录 + Store A/B 隔离’子项，整体 R3 不能标为完整 PASS”。
5. 若 B 登录失败：记录原文与脱敏截图；不要用账号 A 冒充 B。

### 6.6 隐藏续期（Renew A/B hidden）：L7、R6 真实部分与焦点/节流

对应：L7 真实部分、R6 真实部分（R6 的未实现文案/扩展到期路径见 §6.11）；背景节流/焦点人工观察。

1. **前置条件**：该账号在**本次应用运行中**已有可续期登录（刚捕获的真实登录，或刚 `Inject test token`）。退出重启后内存中的 `saved` 登录会丢失；此时点击 `Renew A (hidden)` 会显示 `没有可续期的会话：请先登录该账号或注入测试 token`（这是预期前置错误，不是续期结果）。
2. **记录续期前状态**：在 `Captured logins` 记录该账号当前 `token` 脱敏串（前缀 + 长度）与 `expires`，供后续判断 rotated/extended/unchanged。
3. **执行**：点击 **Renew A (hidden)**（或 **Renew B (hidden)**）。预期：打开隐藏、不聚焦的 1200×825 `login-a`/`login-b` 窗口，加载 `https://www.nio.cn/`，deadline 30 s；页面 `finished` 后 8 s settle 读取；结束时销毁窗口，不应出现在屏幕上。控制 UI `activeLogin` 显示 `login-a active: hidden renewal · https://www.nio.cn/ · elapsed … ms · deadline 30000 ms`。
4. **不可见/不抢焦点（人工观察）**：在另一个 App 保持焦点（例如编辑器/访达），执行期间观察屏幕、Dock、Cmd+Tab、Mission Control：不应出现新窗口、不应改变前台 App。可辅助记录前台 App：
   ```bash
   lsappinfo info -only name "$(lsappinfo front)"
   ```
   执行前后各记录一次。工作树 `login-lifecycle`（10/10，round-4 刷新）已包含隐藏窗口 `visible/key/main`、`NSApp.isActive`、`WKPreferences.inactiveSchedulingPolicy`（None/raw 2）、隐藏窗口 50 ms/250 ms 定时器 tick 断言，以及 **active-app 基线**（`hidden_renewal_active_app_no_focus_steal`：先显示可见主窗口并 `NSApplication.activate`，使 `app_is_active=true`，再启动隐藏续期；期间 `app_is_active` 保持 true，key/main window 仍是主窗口，隐藏窗口从未 visible/key/main）。见 `evidence/logs/login-lifecycle.stdout.json`（50 ms 定时器 tick 7 次、250 ms 4 次，节奏非满速已如实记录）。round 4 另以 `POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1` 重跑 `login-lifecycle`（10/10，`evidence/verification/logs/login-lifecycle-hold-open-env.stdout.json`）：隐藏续期窗口不会被保持打开，也不会打开 Inspector。人工步骤仍须记录真实站点下的不可见/不抢焦点观察：**PASS** = 执行期间无可见窗口、前台 App 不变、无抢焦点；**FAIL** = 出现窗口、抢焦点或 `lsappinfo` 前台变化。背景节流本身无法仅靠肉眼测定时器：以重跑后的自动检查（`inactiveSchedulingPolicy` 与隐藏窗口 tick）为准；若未重跑或无该证据，在证据中标注“背景节流未验证”，不要仅凭“窗口不可见”判 PASS。
5. **结果判定（`Captured logins` → `Last outcome — account A/B`）**：
   - `method: cookie-change`：在 8 s settle 前捕获到变化的 `nio-account-info`。POC 控制器现在会输出 `renewal_change`（`rotated` / `extended` / `unchanged`，镜像 Electron `NioSession.refresh` 谓词；`timeout`/`closed` 为 null）。请对照脱敏 `token` 前缀/长度与 `expires` 人工复核并记录 `ok`、`elapsed_ms`、`renewal_change`、`user_id`（脱敏）、`expires`、`token` 脱敏串。
   - `method: settle`：8 s 后读取第一个可解析 cookie。`renewal_change` 为 `unchanged`（相同 token+expires）、`rotated`、`extended` 或 `missing`（无有效 cookie）；`ok:false` 或 `login:null` → 会话缺失/过期。注意 POC 控制器**不输出**账号级文案 `官网暂未签发新凭据` / `官网会话需要重新登录`；若需要这些文案，记录“POC 未实现”，不要伪造。
   - `method: timeout`：error `官网响应超时，请稍后重试`（30 s deadline）。**重要**：`nio-probe` 在真实首页 20 s 内未收到 `on_page_load Finished`（`load_finished_event:false`），而隐藏续期的 8 s settle 只在 `finished` 后才开始；因此真实站点隐藏续期可能以 timeout 结束。这是 POC 的真实行为，必须如实记录（可能意味着 L7/R6 真实部分 FAIL，或需要调整加载完成判定），不要当作操作错误。
   - `method: closed`（隐藏窗口被外部销毁）：`ok:false`、`error:null`；`method: settle` 且 cookie 读取失败：error `读取官网会话失败`。记录原文。
6. **重复 B**：对账号 B 执行一次，记录 A/B 各自的续期结果与 store 隔离（A 的续期不应改变 B 的 cookie）。
7. **PASS/FAIL 判定**：
   - L7 真实部分 PASS：真实站点异步续期被捕获（cookie-change 或 settle 返回有效结果）且窗口不可见/不抢焦点；FAIL：timeout/无有效 cookie/可见窗口/抢焦点/服务端拒绝，记录证据。
   - R6 真实部分：仅记录上述可观察结果；因账号级状态文案与 live extended-expiry 路径未实现，**R6 整体保持 FAIL/部分**（见 §6.11），不要把 R6 标为完整 PASS。
8. **证据**：`evidence/interactive/renew.md`（method、elapsed_ms、ok、error、前后 token 脱敏/expires、rotated/extended/unchanged、不可见/焦点观察、自动检查重跑情况）。

### 6.7 重启持久化（R1 真实部分）

对应：R1 真实部分（合成持久化部分已 PASS）。

1. 确保 Store A（或 B）有刚捕获的真实登录；记录 cookie 表属性（`nio-account-info` 的 domain/path/httpOnly/secure/sameSite/expiry/脱敏 value sha256 前缀）与时间。
2. 正常退出应用：托盘菜单 **Quit**（`app.exit(0)`）；记录退出时间。不要用 `kill -9` 代替（R2 已由合成立即退出测试覆盖；R1 要求正常退出/重启）。
3. 重新启动同一二进制，等待几秒后查看 `Store A cookies`（WebKit 自定义 store 销毁/重载后可能短暂显示空，约 0.1–1.8 s，先点 `Refresh status` 或等 2–3 s 再判定，`README.md` §10.1）。记录重启时间与间隔。
4. **PASS**：`nio-account-info` 仍存在，domain/path/HttpOnly/Secure/SameSite/expiry 与脱敏值 sha256 前缀一致，`parsed login` 可解析。**FAIL**：cookie 丢失或属性变化，记录证据。
5. 注意：重启后 `Captured logins` 为空、内存 `saved` 登录丢失，因此 `Renew … (hidden)` 会报 `没有可续期的会话：请先登录该账号或注入测试 token`，这不代表 cookie 持久化失败；不要把该错误当作 R1 失败。记录此现象。
6. 记录完成后如需清理，再 `Clear A`。证据：`evidence/interactive/persist.md`。

### 6.8 真实 token 注入（R9）

对应：R9 真实部分（注入机制自动部分已 PASS：`cookie-inject` 9/9、`ui-commands` 10/10 的 `inject_token` 脱敏回读）。**前提：能安全取得真实完整 token。** round 4 新增 debug-only `POC_HOLD_OPEN=1` 保持窗口打开路线，使下面的检索与注入观察程序可执行；R9 在用户实际完成检索与注入前保持 **PENDING_USER**。

#### 6.8.1 POC 支持什么、缺什么

- **支持注入**：控制 UI 的 `Account`（A/B）、`Token`、`User`、`Days` 字段与 **Inject test token** 按钮调用 Tauri 命令 `inject_token`（`src/commands.rs`）。它把 `nio-account-info` 写入所选 Store：domain `.nio.cn`、path `/`、Secure、SameSite=Lax、**HttpOnly=false**（POC 无法设置 HttpOnly，与 Electron `seedSiteCookie` 一致）、expiry `floor(expiresAt/1000)` 或 now+604800 s；同时把解析出的登录存入内存 `saved`，供 `Renew … (hidden)` 使用。输入校验：token 需匹配 `^[\w.~+/-]{16,8192}={0,2}$`，否则报 `token 不符合 ^[\w.~+/-]{16,8192}={0,2}$`。
- **缺少完整 token 获取/导出**：控制 UI 与 `get_status` 只返回 `nio-account-info` 的脱敏值（`[redacted: N chars, sha256:…]`）与 4 字符前缀 + 长度的 `token_redacted`；`inject_token` 返回的 `InjectedCookie` 只含 `value_len`/`value_sha256_prefix` 与 cookie 元数据（无完整值）；POC 没有会话文件/导出命令/API。因此**不能**从控制 UI/`get_status` 取到完整 token。
- **获取完整值的 POC 内方式（debug + Web Inspector + hold-open；hold-open 钩子与 Inspector 打开期间窗口生命周期已运行时验证，真实 Storage 读取由用户执行）**：
  - 用 **debug 二进制**并同时设置两个 debug-only 环境变量启动：
    ```bash
    cd /Users/kale/NIO-Mate-poc/poc/tauri-poc
    POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1 ./target/debug/nio-mate-tauri-poc
    ```
  - `POC_OPEN_DEVTOOLS=1` 在可见交互登录窗口创建时打开原生 Web Inspector（已有钩子，`devtools_open=true` 已验证）。
  - `POC_HOLD_OPEN=1` 在该可见交互登录窗口捕获 `nio-account-info` 后**保持窗口打开**，不再约 250 ms 自动关闭；门控为 `show && !hidden && env == "1"`（`hold_open_requested`），release 构建编译期移除；隐藏续期（`Renew A/B (hidden)`）与隐藏 autotest 窗口即使设置变量也不会被保持打开或打开 Inspector。两个钩子均不新增 capability、IPC 命令、初始化脚本或导航/ACL 改动（`hold-open-check` 的 `no_business_ipc_while_held` 验证 `ping` 与 `plugin:app\|version` 仍被 ACL 拒绝）。
  - 未设置变量时默认行为不变：登录窗口在捕获后约 250 ms 内自动关闭（round-4 `login-capture` 12/12，`inject_to_outcome_ms=56.6`，`window_closed=true`）。
  - 运行时证据：`hold-open-check` debug **6/6**（`hold_open=true`、`devtools_open=true`、捕获保持 60.0 ms、捕获后 1500 ms 窗口仍打开、无 outcome/`saved`、手动关闭 62.4 ms 内以 `cookie-change` ok=true 完成、完整 token 仅内存）；release `hold-open-check` **3/3**（两个 env 均设置仍 `hold_open=false`、`devtools_open=false`、`is_inspectable=false`、62.2 ms 自动关闭）；`login-lifecycle`（两个 env）**10/10**（隐藏续期不受影响）；`devtools-hook-check` **12/12**（仅 `POC_OPEN_DEVTOOLS=1`，仍自动关闭 65.2 ms）。证据：`evidence/verification/logs/hold-open-check.stdout.json`、`release-hold-open-check.stdout.json`、`login-lifecycle-hold-open-env.stdout.json`、`devtools-hook-check.stdout.json`。
  - 若窗口仍关闭（未设 env、release 构建或隐藏窗口），记录“观察方法受限，未确认”，不得推断 PASS；Safari Develop 菜单附加仍未做运行时验证。要彻底消除该限制需后续实现 debug-only 的原生内存内转移（从 Store A 的 `WKHTTPCookieStore` 读取完整 cookie/`WebLogin`，在 Rust 内直接注入 Store B 或写入加密会话文件，不经 UI/日志），或补齐会话文件加密/导出；**不得**为 R9 把完整 token 暴露到 UI/日志/证据。
- **额外限制**：`inject_token` 用 `seed_cookie_value(token, None, user_id)` 重新构造 cookie JSON（键为 `token`、`token_type:"Bearer"`、`type:"login"`、`brand:"nio"`、`avatar`、`nike_name`、`account_id`），**不是**直接注入真实 cookie 原始值。若真实站点要求 `access_token` 或其他字段，注入后站点可能不认；这是 R9 需要观察的结果，不能由注入回读推断 PASS。

#### 6.8.2 安全获取完整 token（不落盘、不打印）

1. 用 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1 ./target/debug/nio-mate-tauri-poc` 启动（debug 二进制），点击 **Login A**（或 B）。可见 1200×825 登录窗口在 `https://www.nio.cn/` 打开，原生 Web Inspector 随之打开；控制 UI active 行显示 `… · hold-open (debug POC_HOLD_OPEN=1): window will stay open after cookie capture`。
2. 完成真实登录（§6.4）。站点写入 `nio-account-info` 后约 250 ms 内控制器捕获它（`capture_held=true`），active 行变为 `… · hold-open (debug POC_HOLD_OPEN=1): cookie captured — close window to finalize`；**登录窗口与 Inspector 保持打开**，`Captured logins` 此时尚未更新（手动关闭时才完成）。若 cookie 在 Login A 启动前已存在（例如刚 `Inject test token`），第一次轮询即捕获并保持窗口打开。
3. 在 Web Inspector 中打开 **Storage → Cookies → `https://www.nio.cn` / `.nio.cn` → `nio-account-info` → Value**（Storage 可显示 HttpOnly cookie 的完整值；`document.cookie` 看不到 HttpOnly）。记录 Domain/Path/Expires/HttpOnly/Secure/SameSite 与 Value 长度（之后与控制 UI 的 `[redacted: N chars, sha256:…]` 对照）。
4. **不要截图 Value 列、不要写入文件、不要粘贴到终端/聊天/REPORT/证据**。复制 Value 到剪贴板后，用内存解码把 token 写回剪贴板（不打印到终端）：
   ```bash
   # 剪贴板中为 nio-account-info 的完整 Value（URL 编码 JSON）；以下命令只把 token 写回剪贴板，不输出到终端
   pbpaste | python3 -c 'import sys,urllib.parse,json; d=json.loads(urllib.parse.unquote(sys.stdin.read().strip())); sys.stdout.write(d.get("access_token") or d.get("accessToken") or d.get("token") or "")' | pbcopy
   ```
   在控制 UI 的 `Token` 字段按 Cmd+V 粘贴；**随后立即清空剪贴板**：`pbcopy < /dev/null`。若输出为空，不要猜测字段；在内存中检查 JSON 键名，不要把完整值打印出来。
5. 同样方式取 `user_id`（字段 `user_id`/`userId`/`account_id`）到剪贴板并粘贴到 `User` 字段，再清空剪贴板：
   ```bash
   # 重新复制完整 Value 到剪贴板后执行；仅把 user_id 写回剪贴板
   pbpaste | python3 -c 'import sys,urllib.parse,json; d=json.loads(urllib.parse.unquote(sys.stdin.read().strip())); sys.stdout.write(str(d.get("user_id") or d.get("userId") or d.get("account_id") or ""))' | pbcopy
   # 粘贴到 User 后：
   pbcopy < /dev/null
   ```
   `User` 会显示在控制 UI 的 `parsed login` 与 cookie 表中；截图/记录时脱敏。
6. `Days`：按真实 cookie 的剩余有效期估算（例如剩余 3 天填 3）；`Days` 为 0/非正数时 `expiresAt=null`，cookie 取 now+7 天。不要记录完整 token/Value；证据只记值长度、sha256 前缀、脱敏 token、到期时间。
7. **关闭窗口完成登录**：点击登录窗口的红色关闭按钮，或点击控制 UI 的 **Cancel active**。控制器立即以 `cookie-change` `ok=true` 完成（实测约 62 ms），`Captured logins` 显示脱敏 outcome（`user_id`、expiry、`token_redacted`、`elapsed_ms`）；完整 token 只存入 Rust 内存 `saved` 供 `Renew A (hidden)` 使用，不进入 `get_status`/历史/outcome JSON/控制 UI/证据。窗口与 Inspector 一起关闭。保持期间 250 ms 轮询继续，若站点轮换 `nio-account-info`，最新值替换保持值；5 分钟交互 deadline（300000 ms）仍适用，到期会关闭窗口并同样以 `cookie-change` `ok=true` 完成已捕获登录；在捕获前关闭/取消仍为 `method: closed`、error `已取消登录`。

#### 6.8.3 注入与验证

1. 选择目标账号（建议先 `Clear A`/`Clear B` 确保干净；注入会覆盖同名 cookie），粘贴 token/user，点 **Inject test token**。
2. **预期回读**：状态 `injected into store A (expires <ISO>)`；`Store A cookies` 出现 `nio-account-info`：domain `.nio.cn`、path `/`、`secure: true`、`httpOnly: false`（POC 限制）、`sameSite: lax`、expiry、`value: [redacted: N chars, sha256:…]`、`parsed login` 的 `user_id`/expiry/`token_redacted`。注意 `Captured logins` 只显示最近一次登录/续期结果，注入本身不更新该卡片；以 cookie 表与状态消息为准。若未附加 webview，WebKit 可能约 2 s 后才可见（`inject_token` 最多轮询 8 s；round-4 `ui-commands` 实测 2.80 ms）。
3. **验证请求携带 cookie 且站点视为已登录**（R9 真实验收核心，round 4 起可执行）：
   - 保持以 `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 启动的 debug 应用运行，在 **Inject test token** 写入 Store A 后点击 **Login A**。可见窗口打开 `https://www.nio.cn/` 时注入的 cookie 已在 Store A 中；第一次轮询捕获它并**保持窗口打开**（active 行 `cookie captured — close window to finalize`），因此可在 Inspector 的 **Network** 查看对 `www.nio.cn` 的请求是否带 `Cookie: nio-account-info=…`（**只记录“存在该 Cookie 头”/域名/状态，不截图或复制完整头**），并在 **Console**/页面 DOM 查看站点是否显示已登录状态/接口是否已认证（不要复制敏感值）。记录观察结果；随后关闭窗口完成捕获，再按需观察 `Renew A (hidden)` 的 outcome（`method`/`ok`/`error`/`elapsed_ms`/脱敏 `token`/`expires`）。
   - **只有未设置 `POC_HOLD_OPEN=1`（或 release 构建/隐藏窗口）时**，`Login A` 才会在约 250 ms 内捕获并自动关闭、无法观察页面；该自动关闭行为仍用于默认路径与 `login-capture`。在这种情形下不要用 Login A 验证注入后的登录态，记录“观察方法受限，未确认”。
   - **隐藏续期（`Renew A (hidden)`）不受 hold-open 钩子覆盖**：它保持隐藏，内置 Inspector 不可检查；观察其 8–30 s 存续期需依赖 Safari Develop 菜单附加（仍未做运行时验证）。优先使用上面的保持打开 Login A 路线观察请求/状态，并如实记录隐藏续期的观察限制。
   - 若窗口仍关闭或无法观察（例如 hold-open 未生效），记录“观察方法受限，未确认”，R9 真实部分保持 PENDING/未验证，不要推断 PASS。
4. **PASS/FAIL 判定**：PASS 需同时满足——注入属性符合 `seedSiteCookie`（`.nio.cn`、`/`、Secure、SameSite=Lax、expiry；HttpOnly=false 为已知限制）、观察到 `www.nio.cn` 请求携带该 cookie、站点按已登录处理（或续期返回有效新凭据/已认证响应）。若仅回读成功但站点不认/无法观察请求：不得 PASS；记录为 FAIL/未确认，并注明 cookie 字段结构差异或观察限制。
5. **清理**：`Clear A`；确认 cookie 表 0 cookies；确认剪贴板已清空（`pbpaste | wc -c` 为 0）；检查证据/日志无 token。证据：`evidence/interactive/inject.md`（只含长度、sha256 前缀、脱敏 token、属性、结果、观察方法）。
6. **状态**：R9 保持 **PENDING_USER**，直到用户实际完成真实 token 检索与注入观察并保存脱敏证据（§6.12/§6.13）。

### 6.9 清空、取消与状态复核（R5 交互复核）

1. **Cancel active**：有活动登录窗口时点击 **Cancel active**；预期窗口关闭，`Captured logins` 记录 `method: closed`、error `已取消登录`；无活动窗口时为 no-op（状态 `cancel requested`，不报错）。记录结果。
2. **Clear A / Clear B**：先结束活动登录窗口并等待约 2–3 s；点击 **Clear A**（或 B）。预期状态 `cleared store A: N records, M cookies deleted, 0 remaining`；`Store A cookies` 显示 `0 cookies · website data records: 0`；另一 store 的 cookie 表与计数保持不变（记录前后计数/脱敏 sha256 前缀）。若因 WebKit 异步重载出现残留（`remaining_cookies > 0`），等待几秒后再点一次 Clear 并记录；`clear_store_sync` 会连续 8 次空读验证。
3. **清除后可续期状态**：点击 `Renew A (hidden)` 应报 `没有可续期的会话：请先登录该账号或注入测试 token`，确认内存 `saved` 已清。
4. **限制**：控制 UI 不提供 localStorage/IndexedDB 回读；`cookie-clear` 自动测试覆盖合成 localStorage/默认 store 隔离，交互步骤只记录 cookie 表/状态消息/另一 store 未变，不要声称手工验证了 localStorage。
5. 证据：`evidence/interactive/clear.md`。

### 6.10 T2 全屏 Space 人工视觉子项

- **背景**：`results.json` 当前 T2 为 **PENDING_USER**（自动部分 PASS，视觉子项未执行），自动回读为 `ns_window_level=101`（`NSPopUpMenuWindowLevel`）、`collection_behavior_raw=321`（`CanJoinAllSpaces | IgnoresCycle | FullScreenAuxiliary`），**未做全屏 Space 视觉确认**（`notes/build-tray.md` §5.9）。按 `notes/desktop-spec.md` §8 T2 的验收条件（面板须显示在全屏 App 之上并出现在每个 Space），仅有 level/collectionBehavior 回读不足以完成视觉验收；执行本子项并通过后可补全视觉证据并回填为 PASS，**未执行或失败时不得把 T2 记为完整 PASS**（应为 FAIL/部分）。
- **步骤**：
  1. 启动交互应用（`./target/debug/nio-mate-tauri-poc`）；在菜单栏确认托盘图标/标题（`蔚来`，tooltip `NIO Mate`）。
  2. 打开一个全屏 App（例如 Safari 全屏窗口）占据当前 Space；将鼠标移到屏幕顶部唤出菜单栏；左键点击托盘图标（或右键 → **Show Panel**）。观察面板（342×470，标题 `NIO Mate`）是否出现在全屏 App 之上；截图（脱敏）并记录。
  3. 用 Mission Control 新建第二个 Space，切换到该 Space，再次点击托盘图标，确认面板出现在当前 Space；切换 Space 验证不串屏/不丢面板。
  4. 点击面板外区域，确认失焦自动隐藏（`Focused(false)` → hide）；再次点击托盘可显示（注意 350 ms 防抖）。
  5. 可选：`POC_TRAY_DEMO=1 ./target/debug/nio-mate-tauri-poc` 会跳过主窗口并在真实托盘位置显示面板，便于截图；全屏交互仍以正常交互模式为准。
- **PASS/FAIL**：面板在全屏 App 之上且每个 Space 均可见、可隐藏/再显示 → 通过并回填 T2 为 PASS；任一项失败记录现象与截图，T2 判为 FAIL。证据：`evidence/interactive/t2-fullscreen.md` + 脱敏截图。

### 6.11 明确不纳入交互清单的 FAIL / 不可用户测试行

以下行在 POC 中缺少实现或验收依赖未实现组件，**真实账号也无法使其 PASS**；有意不列入 §6.4–§6.10 的交互清单。若对账后 `results.json` 状态调整，以最新状态为准，但不得用真实账号证据把它们改为 PASS。

| 行 | 为什么不可用户测试 / 应为 FAIL | 可单独记录的人工子项 | 证据/说明 |
|---|---|---|---|
| R7 跨日自动静默续期 | POC 只有手动 `Renew A/B (hidden)` 按钮；源码没有自动续期定时器（控制 UI 只有 1 s 状态刷新 `setInterval`）、没有 fetch log `蔚来官网已更新会话`、没有账号级状态文案 `官网暂未签发新凭据` / `官网会话需要重新登录`。保持应用 ≥24 h 也不会自动续期，不能关闭 R7 | 无（手动隐藏续期属于 L7/R6，不是 R7）；若坚持观察 ≥24 h，只能记录“未发生自动续期”，结论仍是 FAIL | `src/control_ui.html`、`src/login.rs`、`src/account.rs`（分区辅助函数 `dead_code`）、`README.md` |
| A5 原生短信/密码登录网关 | `requestLoginCode` / `loginWithSms` / `loginWithPassword` / `hashPassword` / pepper / hybrid OAEP 未实现；无 mock 对等证据；A6/A7 已 FAIL；真实账号无法调用不存在的网关。注意 A1/A2 是 WebView 站点登录，不等价于 A5 原生网关 | 无 | `REPORT.md` §2、`README.md` 范围、`results.json` A5/A6/A7 |
| S4 Sidecar 隐藏续期 / Black-Box 服务端接受度 | `sidecar/` 只有预算/启动测量脚本，没有 `BrowserLoginProvider`（S5 FAIL）；无法通过 sidecar 执行真实登录/续期/Black-Box；且 sidecar 预算/公证本身 FAIL/UNKNOWN | 无（需先实现 S5 与修复预算/签名） | `notes/sidecar-budget.md`、ADR 0010、`results.json` S4/S5 |
| R3 轮换事务部分 | 登录前清空新 store、commit 顺序、`SavedLogin.partition`、失败回滚未实现（R4/R8 FAIL）；真实账号只能验证“两账号登录 + Store A/B 隔离”子项，不能使 R3 完整 PASS | **是**：§6.5 的两账号真实登录与 Store A/B 隔离观察；记录时注明整体 R3 仍 FAIL/部分 | `results.json` R3/R4/R8、`README.md`、`src/account.rs` |
| R6 未实现部分 | 控制器已输出 `renewal_change`（rotated/extended/unchanged/missing）用于标记结果，但账号级状态文案 `官网暂未签发新凭据` / `官网会话需要重新登录`、`lastRenewedAt`/rejected 与 NioSession 层不在 POC 中；真实账号 live extended-expiry 仍须记录 | **是**：§6.6 的真实隐藏续期观察（记录 `renewal_change` 与脱敏 token/expires）；整体 R6 仍 FAIL/部分 | `results.json` R6、`src/login.rs`、`src/state.rs` |
| D2 / D4 / D5 | D2（origin/capability，当前 `http://127.0.0.1:*` 通配符与精确 origin 目标）、D4（`.app` 打包/签名/公证）、D5（identifier/userData/迁移；未打包 dev 路径已只读测得，打包/Electron userData/F7 未测）均 FAIL；不是交互登录测试 | 无（见 ADR 0009/0011/0012 与后续阶段） | `results.json`、`docs/adr/0009-d2-desktop-origin.md`、`docs/adr/0011-d4-macos-release-packaging.md`、`docs/adr/0012-d5-identifier-datadir-migration.md` |
| T5 及 T4/T6–T11 等托盘/面板项 | DevTools-open blur 例外未实现（debug 构建可检查，登录窗口可用 `POC_OPEN_DEVTOOLS=1` 打开 Inspector，但面板/登录窗口打开 DevTools 后失焦仍会隐藏）、完整 7 项菜单、resize IPC、30 s 刷新、面板动作、`/api/tray` 等未实现；非交互登录闸门 | 仅 §6.10 的 T2 全屏 Space 视觉子项 | `notes/build-tray.md`、`results.json` T4–T11 |
| A6/A7、S1/S2/S5/S6、R4/R8、F1–F8、O1/O2/O5–O8、L4（macOS <14 分支未执行）等 | 未实现/部分验证/延后/环境无法执行，不属于真实账号交互登录清单（S3 为 PASS，T12/T1/L6 为 FAIL/部分等同样不在本交互清单） | 无 | `results.json`、`REPORT.md` §4/§7 |

**D1（决策行）**：不是按钮测试，而是上述真实闸门完成后的决策输入。ADR 0008 当前为 **Proposed**；执行完 §6.4–§6.8 后，在 `evidence/interactive/d1-summary.md` 汇总 P1–P5、A1–A4、L2/L7、R1、R3 隔离子项、R6 真实子项、R9 的真实结果（R7/A5/S4 不可由真实账号关闭，见 §6.11），并更新 ADR 0008：若真实登录/续期/Black-Box 闸门全部 PASS，按 ADR 0008 选择 WKWebView（仍须补齐 R3/R4/R8 事务、A5–A7 或明确仅用 WebView 登录、会话加密、bridge 等）；若任一 FAIL，按迁移计划 §7.3 采用 Chromium sidecar；若 sidecar 预算/签名也不通过，保留 Electron 登录 helper 或重新评估，不得为“纯 Tauri”牺牲登录可靠性。**在 D1 裁决记录前，D1 保持 PENDING_USER。**

### 6.12 证据记录、脱敏与泄漏检查

1. **记录清单**（逐项回填矩阵）：
   | 交互步骤 | 对应行 | 必须记录的内容 | 建议文件 |
   |---|---|---|---|
   | 启动/版本/origin 自测 | O1 运行时冒烟（仅记录，不改 O1 完整状态） | 端口/是否回退、origin 自测 4 项、app info、macOS/arch/WebKit/Tauri/wry | `evidence/interactive/startup.md` + 截图 |
   | Login A 页面/网络/Console/TLS/UA | P1–P5 | 脱敏截图、JS/CSP 错误原文、完整域清单（含是否出现 `app.nio.com`）、UA/UA-CH、TLS 逐域结果 | `evidence/interactive/login-a.md` |
   | 短信/验证码/Black-Box/密码 | A1–A4、P3 | 各流程结果、验证码是否加载/完成、`fm.js`/`profile.json` 观察（host/path/状态）、服务端拒绝原文 | 同上 |
   | 真实 cookie 枚举/解析 | L2 | `nio-account-info` 属性（脱敏 value）、parsed login、自动关闭与 method/elapsed | 同上 |
   | Login B + 隔离 | L2（B）、R3 隔离子项 | B 登录结果、Store A/B cookie 表与隔离；注明轮换事务未实现 | `evidence/interactive/login-b.md` |
   | 隐藏续期 A/B | L7、R6 真实子项 | method、elapsed_ms、ok、error、前后脱敏 token/expires、rotated/extended/unchanged、不可见/不抢焦点、是否 timeout | `evidence/interactive/renew.md` |
   | 重启持久化 | R1 真实子项 | 退出/重启时间、cookie 是否存活及属性、重启后 `saved` 为空的提示 | `evidence/interactive/persist.md` |
   | 真实 token 注入 | R9 真实子项 | 获取方式（debug `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 保持 Login A 打开 + Web Inspector Storage）、值长度/sha256 前缀、注入属性/回读、保持打开 Login A 的请求携带 cookie 与站点登录态观察、方法/限制（隐藏续期不受 hold-open 覆盖） | `evidence/interactive/inject.md` |
   | 清空/取消 | R5 交互复核、取消 | 清空前后计数、另一 store 未变、`Cancel active` 结果、清除后续期报错 | `evidence/interactive/clear.md` |
   | T2 全屏 Space 视觉 | T2 人工子项 | 全屏 App、Space 切换、面板是否出现/隐藏、截图 | `evidence/interactive/t2-fullscreen.md` |
   | D1 汇总 | D1 | 上述结果汇总、ADR 0008 裁决建议 | `evidence/interactive/d1-summary.md` |

2. **泄漏检查（写入/提交前必做）**：
   ```bash
   cd /Users/kale/NIO-Mate-poc/poc/tauri-poc
   # 检查是否出现带长值的 nio-account-info 赋值/拼接（排除说明文字需人工复核）
   grep -RInE 'nio-account-info[=:][[:space:]]*"?[A-Za-z0-9%._~+/-]{32,}' evidence/interactive || true
   # 检查 JWT/常见 token 字段与长 base64url 串
   grep -RInE 'eyJ[A-Za-z0-9_-]{10,}|access_token|accessToken' evidence/interactive || true
   grep -RInE '[A-Za-z0-9._~+/-]{40,}' evidence/interactive || true
   # 确认脱敏标记存在
   grep -RIn 'redacted' evidence/interactive | head -20
   ```
   逐条人工复核命中项（URL、sha256 前缀可能误报）；确认所有 `nio-account-info` 值均为 `[redacted: N chars, sha256:…]` 或仅长度/sha256 前缀，无完整 token/cookie；截图逐张检查已遮挡手机号、验证码、用户 id、其他 cookie 值、Token 输入框和 Web Inspector 敏感列。确认剪贴板已清空（`pbpaste | wc -c` 输出 0）。
3. **POC 自身脱敏边界（源码核查）**：`src/state.rs::cookie_to_json` 对 `nio-account-info` 始终脱敏，其他 cookie 保留明文；`src/account.rs::redact_token` 仅保留 4 字符前缀 + 长度（≤8 字符仅长度）；`src/cookie.rs::InjectedCookie` 只含 `value_len`/`value_sha256_prefix` 与 cookie 元数据（无完整值）；`AppState.logins.saved` 完整 token 仅在内存、从不序列化；`src/commands.rs::inject_token` 返回脱敏 readback；自动测试含 `token_never_in_status_or_response`、`full_token_kept_in_memory_only`。但 `get_status.requests[].cookie` 含本地服务器原始 Cookie 头、其他 cookie 值明文、用户自建证据无自动脱敏——因此仍需上述人工检查。
4. **提交前**（仅当用户/评审决定提交时；本任务禁止 commit）：检查 `git -C /Users/kale/NIO-Mate-poc status --porcelain`，确认 `evidence/interactive/` 中无敏感值；主仓库 `/Users/kale/NIO-Mate` 保持未改动。

### 6.13 完成后的矩阵回填与判定

- 仅当某行的**全部验收条件**均由已执行证据满足时，才把该行从 PENDING_USER 改为 PASS；证据必须写入 `evidence/interactive/` 并引用到报告/`results.json`。
- 含未实现部分的 R3、R6、R7、A5、S4 等按 §6.11 保持 FAIL/部分；可执行的人工子项单独记录，不提升整行状态。T2 若执行 §6.10 且通过，可补全视觉证据；若失败或未执行，不得把 T2 记为完整 PASS。
- 完成 §6.4–§6.9（R9 使用 §6.8 的 hold-open 路线）后按 §6.11 的 D1 规则汇总并更新 ADR 0008；在此之前 D1 保持 PENDING_USER，`docs/adr/0008-d1-desktop-login.md` 保持 Proposed。参考：`README.md` §8/§9、`notes/desktop-spec.md` §8/§10、ADR 0008/0010/0011/0012/0013。

---

## 7. 已知限制与风险（Known limitations / risks）

### 7.1 自动化已暴露的限制与偏差

1. **真实 NIO 登录未验证**：PENDING_USER 行为 L2、L7、P1–P5、A1–A4、R1、R9、T2、D1（共 15 行，见 §4/§6）。R7（跨日自动续期）、A5（原生网关）、R3（轮换事务）、R6（账号级文案/扩展到期）、S4（sidecar 验收）因 POC 缺少实现而记 FAIL，不是用户可关闭项（§6.11）。WKWebView 是 WebKit 引擎，UA 可覆盖但 fingerprint / UA-CH 不同；同盾 Black-Box 与网易验证码是否被服务端接受，只有真实登录能判定（迁移计划 §7.3 闸门）。ADR 0008–0013 均为 Proposed。
2. **登录 HTTP 状态不可观察**：Tauri 2.13 的 `on_page_load` 只给 `Started`/`Finished`，无状态码；Electron `did-navigate status >= 400` 错误路径未移植；加载失败表现为 deadline 超时。`nio-probe` 还发现 `PerformanceNavigationTiming.responseStatus` 为 `null`。
3. **Cookie 观察采用 250 ms 轮询**：不是 `WKHTTPCookieStoreObserver`（observer 已由 scout 验证可行，但不提供 per-cookie cause/removed 标记）。已新增 removed-cookie 运行时测试（`login-capture` 的 `removed_cookie_ignored_no_capture`：外部 `WKHTTPCookieStore.deleteCookie`（round-4 delete_call_ms 30.1）删除后 1200 ms 轮询窗口内窗口保持打开、无结果/历史/`saved` 登录，随后实时 cookie 仍被捕获），但轮询快照差分仍**不报告 removed 事件**（仅因快照中缺失而忽略）；`login-capture` round-4 刷新实测 `inject_to_outcome_ms` 56.6 ms（自动关闭）。L6 因此为 FAIL（部分）。
4. **自定义 store 生命周期怪异行为（macOS 27 WebKit）**：销毁最后一个 webview 会异步拆除 store session（~100 ms），随后 1–2 s 重载 cookies 期间 `getAllCookies` 可能瞬时为空；在重载期间/刚结束清空可能被 stale 内存 cookie 回魂（~0.2–0.6 s 后重现，尽管 `Cookies.binarycookies` 已删）。POC 通过先 `deleteCookie` 再 `removeData`、连续 8 次空读（1.6 s）并删除回魂 cookie 规避；无 webview 时 `setCookie` 需约 2 s 才可见（`inject_token` 轮询最多 8 s）。真实应用必须保留这些等待/验证逻辑。
5. **无 `flushStore` 等价 API**：持久化依赖 WebKit 在窗口销毁/进程退出时刷盘；整改后持久化测试使用真实 SIGKILL（`libc kill(getpid(), 9)`，bash exit 137）覆盖退出延迟 0/100/200/500/2000 ms，6 组 set/verify 均存活（cookie 在启动后 181.1–188.8 ms 观察到）；kill 后线程阻塞等待 SIGKILL 送达，不再使用 `abort()` 回退（避免 134/SIGABRT 竞态）。真实登录后的强制退出与真实站点 cookie 时序仍需交互验证（R1 备注；R7 因无自动续期调度器已记 FAIL）。
6. **`about:blank` 被严格导航守卫拒绝**：`nio-probe` 记录 `nav_blocked=2`（`last_blocked_url="about:blank"`），主 `https://www.nio.cn/` 文档加载成功；需注意未来页面若依赖 about:blank frame 可能受影响。
7. **弹窗被一律拒绝**：若 NIO 登录流程使用 OAuth/第三方弹窗，将被 `on_new_window → Deny` 阻断（需在交互登录中确认是否影响 A1–A4/P4）。
8. **权限计数器未触发**：`permission_denied=0` 因未触发媒体捕获请求（避免 OS 弹窗）；`on_permission_request → Deny` 已注册但未被真实权限请求验证。
9. **端口与 capability**：round-3 时 17659 空闲，全部 debug 运行绑定首选端口 17659（`used_preferred=true`）；round 4 用 dummy TCP listener 主动占用 127.0.0.1:17659（PID 50051）验证忙端口路径：未设 `POC_FORCE_PORT_FALLBACK` 的 `origin-http` 绑定随机端口 **63737**（`used_preferred=false`、`forced_fallback_env=null`，9/9），`POC_FORCE_PORT_FALLBACK=1` 保留 62604（9/9），首选 17659（9/9）保留；O3 PASS。capability 仍使用 wildcard `http://127.0.0.1:*`，非规格要求的精确 origin（D2/O2 FAIL；ADR 0009 为 Proposed）。精确 origin 运行时 `add_capability` 在 scout 中验证可行（`notes/tauri-api.md` §7.5），但 POC 未采用/未复验。
10. **自定义协议观察**：`origin-custom` 中未知路径 `/api/missing` 返回 500 `asset not found: api/missing`（无 SPA fallback），与 scout 早期记录的“custom protocol 对未知路径回退 200 index.html”不同；POC 以实际观察为准。
11. **POC 范围外未实现项**：自动续期调度器（R7：仅手动 `Renew A/B (hidden)` 按钮，无 `NioSession` 60 s 循环 / fetch log `蔚来官网已更新会话` / 账号级状态文案）；轮换事务（R3/R4/R8）；原生登录网关（A5/A6/A7）；`BrowserLoginProvider`（S5，导致 S4 FAIL）；完整托盘菜单/面板动作/resize/数据刷新（T4–T11 的缺失部分）；同步 shim / bridge / 事件（O6/O8）；通知/窗口状态/菜单/自启/单实例/外部链接/迁移（F1–F8，FAIL + DEFERRED 至 Phase 5）；完整 `nio:account` 命令语义与错误文案。
12. **托盘/面板限制**：eager 创建面板（无端口等待/加载失败重试）；无 DevTools-open 例外（debug 构建可检查、登录窗口可用 `POC_OPEN_DEVTOOLS=1` 打开 Inspector，但打开 DevTools 后失焦仍隐藏）；`skip_taskbar` 在 macOS 为 no-op（未打包二进制有 Dock 图标）；仅 3 项英文菜单；`background_throttling(Throttle)` 已在运行时读回 `inactiveSchedulingPolicy` raw 1（近似 Electron）；`window_options` 已改为运行时内省（frame/title/level/collectionBehavior/shadow/opacity/alpha/styleMask/movable/visible/key/main）；但无白闪未断言、`skip_taskbar`/`maximizable` 无直接回读、`rounded_corners` 未配置（12 px 来自 vibrancy/CSS），故 T1 记 FAIL（部分）；多 Space/全屏覆盖仅设置并回读 `collectionBehavior`，未做视觉确认（T2 PENDING_USER）；仅单显示器，多屏与混合 DPI 未实测；`POC_TRAY_DEMO=1` 为演示辅助。
13. **未打包 / 未签名**：纯 cargo 二进制（debug 33,378,512 B / release 13,977,328 B，round-4 重建），无 `.app`、Info.plist、`.icns`、codesign、公证；identifier 为 `local.niomate.tauri-poc`；`~/Library/WebKit/nio-mate-tauri-poc/...` 路径未在签名 `.app` 中确认；未打包 dev 二进制经 `get_status.app.identity_paths` 只读测得 `app_data_dir = ~/Library/Application Support/local.niomate.tauri-poc`（exists=false，未创建）、WKWebView store 根按可执行文件名存在、按 identifier 不存在（`ui-commands` 10/10）；打包 `.app` 的 `app_data_dir()`、Electron userData 与最终 identifier `local.niomate.app` 仍未验证（ADR 0012）；D4/D5 FAIL（ADR 0011/0012 为 Proposed）。
14. **macOS <14 分支未执行**：本机 macOS 27；低于 14 的拒绝逻辑仅代码存在，无法运行验证；macOS 14 最低版本也未实际构建/运行 → L4 FAIL（部分）。
15. **交互冒烟范围**：交互模式仅验证了服务器路由（`/`、`/panel.html`、`/api/panel`、`/api/ping`）与托盘/面板就绪（refreshed 2026-12-24T17:35:51Z，端口 17659，exit 143）；控制 UI 按钮未被自动化点击（命令层由 `ui-commands` 覆盖）。
16. **延后项与计划 §7.1 的 F1 冲突**：F1–F8 为 FAIL 并逐行标注 `DEFERRED:`（计划 §5 Phase 2 项 8 “可后置，见 Phase 5”）；其中 F1（通知点击回调）在计划 §7.1 被列为“已知缺口，Phase 2 验证”。Phase 2 降级决策已写入 `docs/adr/0013-f1-notification-degradation.md`（Proposed，待批准；计划依据为 §7.1 第 418 行与 §11 风险 5 第 561 行：POC 无点击回调/`Notification.isSupported()`；若原生点击回调不可用，则降级为无点击通知（隐藏到托盘提示不变；库存/车辆告警退化为通过托盘/菜单打开或聚焦主窗口），或在 Phase 5 实现 `UNUserNotificationCenter` delegate 原生胶水），但实现与验证仍未完成，该 Phase 2 验证缺口仍未闭合（残余缺口，不静默延后）。
17. **证据/文档刷新状态（round-4 已刷新）**：`evidence/verification/logs/environment.log`（refreshed 2026-12-25T00:28:07Z）、`cargo-test.log`（35 passed）/ `cargo-build.log`（5.32s）/ `cargo-release-build.log`（14.66s）、`evidence/verification/commands-autotest.tsv`、`commands-autotest-extra.tsv`、`commands-release.tsv`、`commands-targeted-round4.tsv`（5 项定向运行）、`evidence/autotest-summary.txt`（套件行 + 追加定向运行）、`exit-*.txt`、`README.md` §7/§8、`notes/*`、`evidence/verification/tray-panel-autotest-crop.png`（292,041 B，520×540）以及 ADR 0008–0013 均已按当前证据刷新。round-4 新日志：`hold-open-check` / `release-hold-open-check` / `login-lifecycle-hold-open-env` / `origin-http-busy-fallback`（stdout/json/stderr/listener/exit）。保留的历史/外部项：round-3 证据（cookie-clear、cookie-rotation、cookie-inject、6 组持久化、origin-http 首选/forced、origin-custom、tray、nio-probe、interactive-smoke、tls-baseline；其源模块 round-4 未改动，时间戳 17:29–18:20Z 早于 round-4 二进制）、`evidence/verification/sidecar-budget-rerun.json` 与 `sidecar-measure-rerun.log`（sidecar 未改动，整改前重测；acceptance 字段已标注为 S4 FAIL）、`notes/build-*.md` 中明确标注“historical”的早期构建数字、`evidence/tray-panel.png`/`tray-menu.png` 等较早截图。
18. **L1 可见窗口运行时内省**：`login-capture`（round-4 刷新 12/12）同时内省一个 `show=true` 的可见交互登录窗口（`login_window_visible_introspected`：window_visible=true、window_is_key=true、window_is_main=true、app_is_active=true、1200×825、style_mask 32783、policy raw 2、is_inspectable=true、user_scripts_count=9、devtools_open=false）与隐藏窗口（`login_window_options_introspected`，window_visible=false；removed-cookie 场景仍以 `show=false` 运行以避免弹窗）。可见窗口由 `LoginConfig::interactive(..., show=true)` 经同一 `build_login_window` 构建（生产 `login_start` 的调用路径）。WKWebView 无 Electron `contextIsolation`/`nodeIntegration` KVC 键，对应性以运行时缺失的 preload/Node globals 与 `window.webkit.messageHandlers=[]` 记录；未使用（已删除）无调用者的 KVC override 探针。
19. **R9 完整 token 获取与注入观察**：控制 UI / `get_status` 仅给脱敏值，POC 无会话文件/导出命令。round 4 提供可执行的 POC 内路线：debug 构建 + `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1`，可见交互登录窗口捕获 `nio-account-info` 后保持打开（窗口与 Inspector 保留），在 Storage → Cookies 读取完整值并用剪贴板内存解码取得 token（不落盘、不打印、不截图），手动关闭窗口以 `cookie-change` ok=true 完成；注入后用同一保持打开的 Login A 在 Inspector Network/Console/DOM 观察站点是否按已登录处理。运行时证据：`hold-open-check` debug 6/6、release 3/3（release 编译期忽略）、`login-lifecycle`（两 env）10/10、`devtools-hook-check` 12/12；Safari Develop 附加仍未运行时验证；隐藏续期窗口不受 hold-open 覆盖、内置 Inspector 不可见；在用户实际完成检索与注入前 R9 保持 PENDING_USER。详见 §6.8。

### 7.2 风险

1. **D1 登录可靠性风险（最高）**：若 WKWebView 中短信/密码/验证码/Black-Box 被拒，必须走 Chromium sidecar；而 sidecar 当前预算/公证未通过（见下），可能出现“两条路都需额外投入”的局面。迁移计划明确不得为“纯 Tauri”牺牲登录可靠性。ADR 0008 仍为 Proposed，D1 未裁决。
2. **Sidecar 体积/RSS 风险**：默认 payload 684.11 MB / 297.19 MB zip、idle RSS 903.87 MB（`ps -o rss=` 口径）显著超预算；只有 trimmed Chromium-only（484.49 MB / 206.63 MB）过体积线，且需要省略 headless shell、强制 `executablePath`、修改 `mystery-box-blackbox.ts` 的 `NIO_CHROMIUM_PATH`。RSS 指标（`ps -o rss=` 求和 vs 物理 footprint）需要 ADR 0010（Proposed）明确口径；若保留 300 MB 阈值，full Chromium 不通过。
3. **Sidecar 签名/公证风险**：S3 签名布局 PASS（13 项嵌套 ad-hoc verify rc 0），但 `spctl` 拒绝；ad-hoc + hardened runtime 启动失败（Team ID / library validation）；公证未测（UNKNOWN）。对外分发需 Apple Developer Program + Developer ID Application 证书，对 Chromium 全部嵌套代码、framework、helper、Node 二进制逐一 inside-out 签名、hardened runtime、时间戳、公证与 stapling；`externalBin` 只支持单可执行文件，Chromium `.app` 需作为 Tauri resources 打包并签名（ADR 0011/0010 Proposed）。
4. **Sidecar 隐藏续期语义风险**：`--window-position=-3000,-3000` 未验证在 Dock/Mission Control/Cmd-Tab 不可见或永不聚焦；headless 模式暴露 `HeadlessChrome` UA（服务端可能检测）；offscreen headed 暴露正常 `Chrome/148.0.0.0` 但窗口仍注册 WindowServer。S4 因无 `BrowserLoginProvider` 记 FAIL，需先实现 S5 并修复预算/签名后再测。
5. **WebKit 引擎差异风险**：UA 覆盖不等于 Chromium fingerprint / UA-CH；`WKWebsiteDataStore` 与 Electron Chromium 分区不共享，Electron → Tauri 升级可能需要重新登录一次（R9 真实 token 注入可缓解，但未验证；完整 token 获取现可通过 debug `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 保持窗口打开后从 Web Inspector 读取，仍需用户真实执行）；迁移计划 §7.4 的 F7 迁移尚未实现（ADR 0012 Proposed）。
6. **Tauri API 缺口风险**：无 HTTP 状态码、无 `flushStore`、无公开 HTTPOnly 属性键（注入 cookie 非 HttpOnly，与 Electron `seedSiteCookie` 一致）、400 天 cookie 上限、自定义 store 生命周期怪癖、`background_throttling` 使用非公开 KVC 键、`skip_taskbar` macOS no-op、无 Tauri CLI 则无 bundle/signing。
7. **托盘/面板等价缺口风险**：7 项菜单、面板动作、resize clamp、30 s 刷新、`/api/tray`、DevTools 例外、端口等待/失败重试未实现；多屏/全屏视觉未验证（T2）；T1 的无白闪/`skip_taskbar`/`maximizable`/圆角无直接运行时证据；T12 无 Electron 参考/像素 diff。这些属于 Phase 5 等价项，需在后续补齐或记录降级 ADR。
8. **D4/D5 发布风险**：无签名 `.app`、productName/identifier 尚未切换为正式值、userData/`app_data_dir()` 迁移未演练、无公证/自动更新方案；发布前需按 ADR 0011 补 Tauri CLI 或手工 bundle + 签名 + 公证流程，并按 ADR 0012 验证 `local.niomate.app`、`~/Library/Application Support/local.niomate.app`、WKWebView 数据目录路径与 F7 迁移/写守卫；D12 自动更新延后至 Phase 5。
9. **测试覆盖风险**：O1/O5 仅合成 canvas/drag 与部分 origin 行为，未覆盖 Leaflet/dnd-kit/CSP/真实 cookies 与 Electron 对比；O2 未覆盖 iframe/subframe invoker 矩阵；F8 未覆盖 WebKit 渲染一致性；T12 未做 Electron 参考/像素 diff；T2 未做全屏 Space 视觉确认；L4 未在 macOS 14 或 <14 执行。不能据当前部分代理验证推断生产等价。
10. **证据/ADR 一致性风险**：round 4 已按当前代码/证据刷新 ADR 0008–0013、README/notes/summary/TSV/environment.log 与 results.json；round-3 全量重跑证据在保留模式代码路径与核心模块未变时保留并明确标注时间（round 4 改动的是 src/autotest.rs 新增 hold-open-check、src/login.rs 的 POC_HOLD_OPEN 门控、src/state.rs 与 src/control_ui.html）。后续任何 `poc/` 源码或测试改动都必须再次 `cargo build` / `cargo build --release --features custom-protocol` / `cargo test` / `scripts/run-autotests.sh` 并同步刷新证据与 ADR，否则会再次出现源码/二进制/证据漂移。F1 的 Phase 2 验证缺口未闭合（ADR 0013 为 Proposed，待批准；F1 保持 FAIL/DEFERRED）。

---

## 8. 下一步（Next steps，含提交 / 分支状态）

### 8.1 提交 / 分支状态（截至本报告生成时）

- 工作树：`/Users/kale/NIO-Mate-poc`，分支 **`feat/tauri-poc`**，HEAD **`6929cbf78b6eead58277143d9f236b315cb1c800`**。
- `git status --porcelain`（round-4 结束时，与 round-3 相同）：修改 `docs/architecture-roadmap.md` 与 `docs/contracts/README.md`（各追加 ADR 0008–0013 索引行）；未跟踪 `docs/adr/0008-d1-desktop-login.md`、`0009-d2-desktop-origin.md`、`0010-d1-chromium-sidecar-budget.md`、`0011-d4-macos-release-packaging.md`、`0012-d5-identifier-datadir-migration.md`、`0013-f1-notification-degradation.md` 与 `?? poc/`（整个 `poc/` 目录尚未提交）。`evidence/verification/logs/git-state.log` 为初始快照（仅 `?? poc/`）；`git-state-final.log` 为 round-3 刷新（含上述 `M` 与 `??` 条目）。
- 本报告与 `evidence/results.json`、`notes/desktop-spec.md` 已对账更新（仍在未跟踪的 `poc/` 下）。
- ADR：`docs/adr/0008`–`0013` 均为 **Status: Proposed** 的新增未跟踪文件，未提交。
- 主仓库 `/Users/kale/NIO-Mate`：**未触碰**，`git status --porcelain` 为空，分支 `main`，HEAD `6929cbf78b6eead58277143d9f236b315cb1c800`。
- **本次未执行任何 commit / push / checkout / stash 操作**。后续建议（由用户/评审决定）：在 `feat/tauri-poc` 上审查后提交 `poc/` 与 ADR 草案；不要直接提交到 `main`；在 D1/D2/D4/D5 裁决后再合并文档更新（`docs/contracts/README.md` 决策表、`docs/architecture-roadmap.md` 等）。

### 8.2 技术下一步

1. **执行 §6 交互式真实 NIO 登录测试**（仅限仍为 PENDING_USER 且用户可执行的行：L2、L7、P1–P5、A1–A4、R1、R9、T2、D1；R3/R6 的可执行子项见 §6.5/§6.6，不提升整行状态；R7/A5/S4 见 §6.11，不在交互清单），R9 使用 §6.8 的 debug `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 保持窗口打开路线完成真实 token 检索与注入观察；把记录保存到 `evidence/interactive/`，逐项回填。
2. **裁决 D1（ADR 0008）**：按决策树——若真实登录/续期/Black-Box 闸门全 PASS，选择 WKWebView；若任一 FAIL，按迁移计划 §7.3 采用 Chromium sidecar；若 sidecar 预算/签名也不通过，保留 Electron 登录 helper 或重新评估预算（不得牺牲登录可靠性）。
3. **裁决 ADR 0010（sidecar 预算）**：明确 RSS 指标口径（`ps -o rss=` 求和 vs `footprint -p` 物理 footprint）与阈值；若走 sidecar，决定是否采用 trimmed Chromium-only（484.49 MB / 206.63 MB）并落实 `executablePath` / `NIO_CHROMIUM_PATH`、`--no-shell` 安装与端到端启动验证；决定 Developer ID + 公证方案或仅本地 ad-hoc 使用；先实现 `BrowserLoginProvider`（S5）再补做隐藏 offscreen 窗口语义与真实站点续期/Black-Box 服务端接受度（S4）。
4. **落实 D2（ADR 0009）**：保留本地 HTTP 同源默认；把 `capabilities/app.json` 的 wildcard 替换为按实际端口在运行时 `add_capability` 的精确 origin capability，并复验回退端口下 main/panel IPC、login 业务 IPC 全部 ACL 拒绝、iframe/subframe 拒绝；补做 Leaflet/dnd-kit/CSP/真实 cookies 与 Electron 对比（O1/O5/O2）。
5. **补齐托盘/面板与 IPC 缺口（若进入 Phase 5）**：7 项托盘菜单、30 s 更新、面板动作与 `resize` clamp、`/api/tray`、`nio:tray:refresh`、DevTools-open 例外、端口等待/失败重试；补 T1 的无白闪/`skip_taskbar`/`maximizable`/圆角证据、T2 全屏 Space 视觉确认、T12 Electron 参考/像素 diff/签署视觉检查；同步 shim / `window.nioAccount` / `window.nioTray` 与事件契约（O6/O8）。
6. **D4/D5（ADR 0011 / 0012，均为 Proposed）**：接入 Tauri CLI 或手工打包 `.app`（Info.plist / icon.icns / 签名 / 公证），按 ADR 0011 的 macOS-only、`productName: NIO Mate`、category `public.app-category.utilities`、ad-hoc 稳定 designated requirement 或 Developer ID + 公证；按 ADR 0012 验证正式 identifier `local.niomate.app`、`~/Library/Application Support/local.niomate.app`（`app_data_dir()`）与 WKWebView 数据目录；实现并演练 F7 暂存式迁移与双写/降级守卫；决定自动更新（D12 延后至 Phase 5）。
7. **实现 POC 缺失的登录能力**：账号轮换事务（R3/R4/R8）、原生登录网关 + `login-device.json` + 临时 Black-Box 分区（A5–A7）、会话文件加解密与 `seedSiteCookie` 注入（R9 真实登录）、`SavedLogin` / `NioSession` 续期状态机与账号级状态文案（R6）、自动续期调度器（R7：60 s 循环、fetch log `蔚来官网已更新会话`、睡眠/唤醒）；若 D1 选择 sidecar，实现 `BrowserLoginProvider`（S5）并重测 S4。
8. **延后项 F1–F8 与 F1 降级 ADR**：F1–F8 按 desktop-spec §9 在 Phase 5 实现；F1 的 Phase 2 降级决策已写入 ADR 0013（Proposed，待用户/评审批准）：批准前保持 F1 FAIL/DEFERRED；随后在 Phase 5 实现通知点击回调（或按 ADR 0013 的降级语义实现）并补做验证。round-4 已刷新 README §7/§8、autotest-summary、environment.log、cargo 日志、TSV、crop、notes 与 ADR 0008–0013；后续若再改源码，必须重新构建/重跑并同步刷新。
9. **保持门禁**：在上述真实闸门闭合前，不要把 D1/D2/D4/D5 或任何 PENDING_USER/FAIL 行标记为 PASS；若修改 `poc/` 实现或调用路径，重新运行 `cargo test`、`scripts/run-autotests.sh`、release 冒烟与 sidecar 重测，并更新 `results.json` 与本报告。

---

## 9. 证据索引（Evidence index）

| 路径（相对 `poc/tauri-poc/`） | 内容 |
|---|---|
| `evidence/results.json` | 本报告的验证总表：环境、命令（42 条）、70 行矩阵（PASS 13 / PENDING_USER 15 / FAIL 42 / BLOCKED 0）、PENDING_USER 列表（schema `nio-mate-tauri-poc-verification-results-v1`，`generated_at_utc: 2026-12-25T00:28:07Z`） |
| `evidence/cargo-test.log`、`evidence/cargo-build.log`、`evidence/cargo-release-build.log` | 当前构建 / 单元测试日志（35 passed；debug 33,378,512 B @ 2026-12-24T21:13:40Z；release 13,977,328 B @ 21:13:55Z；Finished dev 5.32s / release 14.66s；副本在 `evidence/verification/logs/`） |
| `evidence/logs/cookie-persist-exit-status.txt` | 6 组持久化 set（SIGKILL exit 137）/ verify（exit 0）的真实 UTC 时间与退出码 |
| `evidence/logs/*.stdout.json`、`*.stderr.log` | 各模式 stdout 单行 JSON 与 stderr 日志。round-4 刷新：cookie-js-http 26/26、login-capture 12/12、login-lifecycle 10/10、ui-commands 10/10、release 3 项 9/9、5/5、26/26、origin-http-busy-fallback 9/9（端口 63737）；round-3 保留：cookie-clear 14/14、cookie-rotation 7/7、cookie-inject 9/9、cookie-persist-* ×6、origin-http 首选 17659 9/9、origin-http-forced-fallback 9/9、origin-custom 5/5、tray 28/28、nio-probe 2/2；时间戳 17:29–21:17Z |
| `evidence/<mode>.json` | 各模式 pretty JSON（`cookie-js-http`、`cookie-clear`、`cookie-rotation`、`cookie-inject`、`cookie-persist-set/verify`、`login-capture`、`login-lifecycle`、`origin-http`、`origin-custom`、`ui-commands`、`tray`、`nio-probe`）；round-4 定向运行的 pretty JSON 位于 `evidence/verification/logs/`（`hold-open-check.json`、`release-hold-open-check.json`、`login-lifecycle-hold-open-env.json`、`devtools-hook-check.json`、`origin-http-busy-fallback.json`） |
| `evidence/tray-panel-autotest.png` | 当前 tray 自动测试截图（3440×1440 RGBA，7,438,172 B，2026-12-24T17:31Z；面板可见前后） |
| `evidence/verification/tray-panel-autotest-crop.png` | 当前截图裁剪图（292,041 B，520×540；由 `scripts/crop-tray-screenshots.sh` 生成，本轮因面板位置变为 (2541,36) 而将 autotest 裁剪偏移更新为 y=0,x=2451） |
| `evidence/verification/sidecar-budget-rerun.json`、`evidence/verification/logs/sidecar-measure-rerun.log` | Sidecar 预算重测（payload/zip/RSS/签名/launch；整改前，sidecar 未改动）；`acceptance` / `budget.overall.realNioAcceptance` 字段已由脚本原始 `PENDING_USER` 标注为 FAIL/S4（`acceptance_annotation` 保留原值，原始测量未改动） |
| `evidence/sidecar-budget.json` | Sidecar 首测证据（与重测一致，RSS 约 1% 波动） |
| `evidence/verification/release-evidence/*.json` | release 冒烟证据（origin-http / origin-custom / cookie-js-http） |
| `evidence/tray-panel.png`、`tray-panel-crop.png`、`tray-menu.png`、`tray-menu-crop.png` | 较早的托盘/面板截图（整改前） |
| `evidence/verification/commands-autotest.tsv`、`commands-autotest-extra.tsv`、`commands-release.tsv`、`commands-targeted-round4.tsv` | 当前调用索引（18 条套件调用 + 3 组延迟 + 3 项 release + 5 项 round-4 定向运行；由当前 stdout 日志与 exit 文件生成） |
| `evidence/verification/logs/environment.log`、`tls-baseline.log`、`git-state.log`、`git-state-final.log`、`cargo-test.log`、`cargo-build.log`、`cargo-release-build.log`、`interactive-smoke.log`、`exit-*.txt`、`devtools-hook-check.stdout.json`、`hold-open-check.stdout.json`、`release-hold-open-check.stdout.json`、`login-lifecycle-hold-open-env.stdout.json`、`origin-http-busy-fallback.{json,listener.log}` | round-4 刷新：environment.log 2026-12-25T00:28:07Z（rustc/cargo 1.100.1、WebKit/Safari、round-4 二进制、35 passed、完整构建日志；18:20:03Z 追加 8 域 TLS 基线）；tls-baseline.log 18:20:03Z（8/8 `Verify return code: 0 (ok)`、palm fm.js `http=200 ssl_verify=0`）；cargo 日志 35 passed / 5.32s / 14.66s；git-state-final 为 round-3 刷新（状态未变）；interactive-smoke 为 round-3 保留（17:35:51Z，端口 17659、exit 143）；exit 文件覆盖每次运行；新定向运行日志证明 hold-open 与忙端口回退 |
| `evidence/autotest-summary.txt` | 由 `scripts/summarize-evidence.py` 从当前证据生成的摘要（35 passed、5.32s/14.66s、刷新后的套件行、ok/total 检查数 + 退出码 + UTC 时间）；round-4 定向运行（hold-open-check debug/release、login-lifecycle-hold-open-env、devtools-hook-check、origin-http-busy-fallback）在文件末尾单独追加 |
| `notes/build-core.md`、`notes/build-tray.md`、`notes/tauri-api.md`、`notes/desktop-spec.md`、`notes/sidecar-budget.md` | 构建报告（round-4 §7 更新；§5 与 build-tray §7 已加 historical 标注）、scout 指南、规格（§8 O3/R9 状态说明与基线已对账）、预算报告（acceptance 标注说明） |
| `README.md` | 构建/运行/模式/交互登录步骤与已知 WebKit 行为（round-4 刷新：35 tests、当前二进制/计数/端口/时间、`POC_OPEN_DEVTOOLS` + `POC_HOLD_OPEN` hold-open 路线与 R9 检索步骤、build-tray §8 指针） |
| `docs/adr/0008-d1-desktop-login.md`、`0009-d2-desktop-origin.md`、`0010-d1-chromium-sidecar-budget.md`、`0011-d4-macos-release-packaging.md`、`0012-d5-identifier-datadir-migration.md`、`0013-f1-notification-degradation.md` | 新增 ADR 草案（均 **Proposed**；待交互闸门/预算/发布决策；0008–0012 已于 round-4 按当前矩阵/证据刷新，0009 含忙端口回退，0008 含 R9 hold-open 路线；0013 为 F1 降级决策，待批准，计划引用已更正为 §7.1 第 418 行与 §11 风险 5 第 561 行） |

---

*本报告依据 `results.json` 与所列证据文件编写；未执行或未验证的项目已明确标为 PENDING_USER / FAIL / DEFERRED，不作为 PASS 结论。*
