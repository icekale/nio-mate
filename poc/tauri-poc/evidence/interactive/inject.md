# 真实 token 注入（R9）— 交互证据

- 时间：2026-12-25 10:15–10:29 CST
- 机器/二进制/端口：macOS 27.0 arm64；`./target/debug/nio-mate-tauri-poc` PID 61336（环境 `POC_OPEN_DEVTOOLS=1`、`POC_HOLD_OPEN=1`）；`127.0.0.1:17659`
- Store：A = `79792360-8720-5926-ae16-02009e82ee7a`；B = `2b95be6d-e324-5849-a95d-f0608c4c837b`
- 操作：控制 UI `Clear A` → 从 Store A 磁盘 cookie（`access_token`，91 字符，sha256 `95814f86792f7a32`，`4.0i…`）经剪贴板粘贴到 `Token` / `User` 字段（未打印、未落盘；粘贴后清空剪贴板）→ `Inject test token` → `Login A`（hold-open + Web Inspector）

## 注入回读（Store A）

- 状态：`injected into store A (expires —)`（控制 UI 显示 `—`：响应把到期放在 `cookie.expires_at`，卡片读顶层 `expires_at`；回读 cookie 实际有到期）
- 磁盘解析 `nio-account-info`：domain `.nio.cn`、path `/`、`secure=true`、`http_only=false`、created `2026-12-25T02:16:19Z`、expires `2027-01-01T02:16:19Z`（now+7 天）
- value `[redacted: 306 chars, sha256:8ecff448528ea898]`；JSON keys：`account_id`, `avatar`, `brand`, `nike_name`, `token`, `token_type`, `type`
- token 长度 91、sha256 `95814f86792f7a32`（与真实 token 相同）；user_id `[redacted: 9 chars, sha256:517cf225d7b0ffdd]`（与真实账号相同）
- 属性对照 `seedSiteCookie`：`.nio.cn`、`/`、Secure、expiry；`httpOnly=false`（POC 已知限制）；`sameSite=lax`（`src/cookie.rs` 注入路径 + `cookie-inject` 9/9 自动证据；本次未逐项读取控制 UI 表）

## 保持打开的 Login A 观察

- 点击 `Login A`（debug + `POC_OPEN_DEVTOOLS=1` + `POC_HOLD_OPEN=1`）：可见 1200×825 `蔚来官网登录 · www.nio.cn` 窗口打开，原生 Web Inspector 停靠在窗口底部（Elements / Console）
- `Page load diagnostics`：`login-a` started `2026-12-25T02:17:41.426Z`，finished `2026-12-25T02:17:44.926Z`（`https://www.nio.cn/`）；`nav_allowed=1`、`nav_blocked=2`（`last_blocked_navigation: about:blank`）
- 控制 UI `Last outcome — account A`：`result: ok`、`method: cookie-change`、`error: —`、`elapsed_ms: 300006.094042`、`at: 2026-12-25T02:22:41.088Z`（5 分钟交互 deadline 到期后以 cookie-change 完成）、`user_id` `[redacted: 9 chars, sha256:517cf225d7b0ffdd]`、`expires: 2027-01-01T02:16:19Z`、`token: 4.0i…[redacted:91 chars]` —— 注入的 cookie 被捕获并保持窗口打开，直到 deadline 结束
- 页面：`www.nio.cn` 首页正常渲染（NIO ES9 首屏、导航、`预约试驾`）；页头右上角为通用用户图标（无头像/昵称）
- 点击页头用户图标 → 打开**登录/注册弹窗**（`+86 请输入手机号`、`请输入验证码`、`获取验证码`、`注册/登录`）→ 站点**未**把注入的会话当作已登录
- Inspector Console：页面自身无致命 JS 错误；可见第三方 CORS 报错（`amap` 等，与登录态无关）
- 观察限制：`POC_HOLD_OPEN=1` 下窗口保持到 5 分钟 deadline；Inspector Network 请求头未逐条记录（未直接确认请求携带 cookie 头）；Console 中 `document.cookie` 检查未及读取（窗口已到 deadline 关闭）

## 结论（首次尝试，2026-12-25 10:15–10:29）

- **首次注入（`token` 字段）FAIL**：注入回读成功、属性一致（`httpOnly=false` 为已知限制），但站点不把注入会话视为已登录（点击用户图标进入登录/注册弹窗）。定位为 `seed_cookie_json` 使用 `token` 字段，而真实站点 cookie 使用 `access_token` 字段。

## 修复后复验（2026-12-25 10:58–11:05 CST）— PASS

- 代码修复：`src/parse_web_login.rs::seed_cookie_json` 把注入 JSON 的 `token` 字段改为 `access_token`（其余键 `token_type` / `type` / `brand` / `avatar` / `nike_name` / `account_id` 不变）；`cargo test --offline` 35 passed / 0 failed；`cargo build --offline` debug 33,378,784 B（10:57 CST）。
- 重启 debug 二进制 PID 46812（`POC_OPEN_DEVTOOLS=1`、`POC_HOLD_OPEN=1`，`127.0.0.1:17659`）。
- 从 Store B 真实 cookie 经剪贴板取 token/user（未打印）→ Account A → `Inject test token`：
  - 回读：domain `.nio.cn`、path `/`、`secure=true`、`http_only=false`、created `2026-12-25T02:58:40Z`、expires `2027-01-01T02:58:40Z`（now+7 天）
  - value `[redacted: 321 chars, sha256:a61c46aec8f75c25]`；JSON keys：`access_token`, `account_id`, `avatar`, `brand`, `nike_name`, `token_type`, `type`
  - token 长度 91、sha256 `eb75ce5f7d7ced0c`；user_id `[redacted: 9 chars, sha256:af4c4515d856c704]`（与 Store B 真实账号一致）
- `Login A`（hold-open）：`login-a` finished `2026-12-25T02:59:04.943Z`；页头显示 **我的账号**（此前为通用用户图标）；点击打开账户下拉（`专属顾问` / `账号信息` / `试驾信息`）→ **站点按已登录处理**
- 站点刷新 cookie：Store A `nio-account-info` created `2026-12-25T02:59:02Z`、expires `2027-01-01T02:59:02Z`、value `[redacted: 385 chars, sha256:3af9804929fc8046]`、JSON keys 增加 `name`；token / user_id 不变
- 关闭窗口后 outcome：`result: ok`、`method: cookie-change`、`error: —`、`elapsed_ms: 129836.258875`、`at: 2026-12-25T03:01:11.467Z`、`user_id` `[redacted: 9 chars, sha256:af4c4515d856c704]`、`expires: 2027-01-01T02:59:02Z`、`token: 4.0P…[redacted:91 chars]`
- 观察限制：Inspector Network 请求头未逐条记录；站点登录态（我的账号菜单）与站点主动刷新 cookie 构成端到端证据
- 清理：再次 `Clear A` → `cleared store A: 6 records, 14 cookies deleted, 0 remaining`；Store B 未变（expires `2027-01-01T01:32:37Z`、value sha256 `e05544150bf7a7a4`）；剪贴板 0；Token/User 字段恢复占位值

## 清理（首次尝试后）

- 再次 `Clear A`：`cleared store A: 7 records, 12 cookies deleted, 0 remaining`；Store A `Cookies/` 为空
- Store B 未受影响（`nio-account-info` 仍在：created `01:32:37Z`、expires `2027-01-01T01:32:37Z`、value `[redacted: 515 chars, sha256:e05544150bf7a7a4]`）
- 剪贴板已清空（`pbpaste | wc -c` = 0）；`Token` / `User` 字段已恢复占位值（`poc-test-token-0123456789` / `poc-user`）
