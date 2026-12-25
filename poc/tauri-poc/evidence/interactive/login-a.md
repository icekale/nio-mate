# Login A — 交互证据（部分：Store A cookie 落盘读取）

- 时间：2026-12-25 09:24 CST（cookie created_utc `2026-12-25T01:24:11Z`）
- 机器：macOS 27.0 arm64（沿用 `evidence/verification/logs/environment.log`）
- 二进制：`./target/debug/nio-mate-tauri-poc`（PID 82474；进程环境无 `POC_OPEN_DEVTOOLS` / `POC_HOLD_OPEN`，即默认路径：捕获后自动关闭登录窗口）
- 端口：`127.0.0.1:17659`（`used_preferred=true`，`lsof` 确认 PID 82474 监听）
- Store：A = `79792360-8720-5926-ae16-02009e82ee7a`；B = `2b95be6d-e324-5849-a95d-f0608c4c837b`
- 读取方式：解析 `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<A>/Cookies/Cookies.binarycookies`（应用仍在运行；磁盘快照 mtime 2026-12-25 09:24 CST），在内存中按 `src/parse_web_login.rs` 规则复算；未打印任何完整 cookie/token 值

## 观测结果

- `nio-account-info`：**存在**（Store A）
  - domain `.nio.cn`，path `/`，`secure=false`，`http_only=false`
  - created `2026-12-25T01:24:11Z`；expires `2027-01-01T01:24:11Z`（7 天）
  - value：`[redacted: 408 chars, sha256:1de753f8b6232d86]`
  - JSON keys：`access_token`, `account_id`, `avatar`, `brand`, `nike_name`, `token_type`, `type`
  - token：`4.0i…[redacted:91 chars]`，长度 91，sha256 `95814f86792f7a32`，匹配 `^[\w.~+/-]{16,8192}={0,2}$`
  - `token_type=Bearer`，`type=login`，`brand=nio`
  - user_id：`[redacted: 9 chars, sha256:517cf225d7b0ffdd]`
  - POC `read_login` 判定：接受（`.nio.cn` 去前导点后为 `nio.cn`）；token 非 JWT、JSON 无到期字段 → `expiresAt` 取 cookie 到期 `1798766651000`（`2027-01-01T01:24:11Z`）
- Store A 其他 cookie（仅名称，共 13 个）：`poc_http_cookie`, `poc_secure_cookie`, `poc_js_cookie`（created `2026-12-24T21:17:18Z`，早期自动测试残留）；`tgw_l7_route`, `nio_app_cn_latest_version`, `__snaker__id`, `gdxidpyhxdE`, `AGL_USER_ID`, `sensorsdata2015jssdkcross`, `sajssdk_2015_cross_new_user`, `Hm_lvt_bf6abb7de5f13b8675eeaf952a60be2f`, `_hjSessionUser_3582105`, `_hjSession_3582105`
- Store B：`Cookies/` 目录为空，无 `Cookies.binarycookies`（未登录 B）

## 用户交互观察（2026-12-25，用户口述 + 控制 UI 读取）

- 登录方式：短信登录（手机号 + 短信验证码）
- 验证码：正常（收到并提交成功）
- 网易滑块：**未出现**（用户报告“没有滑块”）；`require_captcha` 流程未被触发
- 页面/流程报错：无（用户报告“没有报错”）
- 登录结果：成功，产生上述有效 `nio-account-info`（Store A，已由 POC `parse_web_login` 规则复算接受）
- 控制 UI `Captured logins` → `Last outcome — account A`（2026-12-25 09:49 CST 读取）：
  - `result: ok`，`method: cookie-change`，`error: —`
  - `elapsed_ms: 47916.733`，`at: 2026-12-25T01:24:11.170Z`
  - `user_id`: `[redacted: 9 chars, sha256:517cf225d7b0ffdd]`
  - `expires: 2027-01-01T01:24:11Z`，`token: 4.0i…[redacted:91 chars]`
- 控制 UI `Page load diagnostics`：`login-a` started `01:23:23.558Z`，finished `01:23:26.633Z`（`https://www.nio.cn/`）；`nav_allowed=1`，`nav_blocked=2`（`last_blocked_navigation: about:blank`），`new_window_denied=0`，`download_denied=0`，`permission_denied=0`
- 部分支持：P1（登录组件可见且可完成登录、无报错，但无截图/网络日志）、P3（登录请求未被服务端拒绝）、P4（登录组件流程可用，但未逐项检查 JS/CSP/iframe/storage 控制台）、P5（流程无证书错误/弹窗，但未逐域做 openssl/ATS 记录）、A1（短信验证码收到、登录成功、有效 cookie）
- 未观察/未触发：密码登录（A2）未执行；错误文案路径未触发；同盾 Black-Box 请求（A4）未在 Web Inspector 中确认

## 尚未记录

- P2：完整域清单（含 `app.nio.com` 是否出现）
- P1/P4/P5：截图、网络日志、Console 错误、TLS 逐域结果
- A2（密码登录）、A3（网易验证码未触发）、A4（同盾 Black-Box 请求本身未观察）

## 状态

待 §6.7–§6.9 完成后统一回填 `evidence/results.json` 与 `REPORT.md` 矩阵（§6.13）；未完成前对应行保持原状态。
