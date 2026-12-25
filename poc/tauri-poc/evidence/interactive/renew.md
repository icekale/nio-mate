# 隐藏续期（Renew A/B hidden）— 交互证据

- 时间：2026-12-25 09:54–09:57 CST（Renew A outcome `2026-12-25T01:54:04.364Z`；Renew B outcome `2026-12-25T01:57:20.283Z`）
- 机器/二进制/端口：同 `login-a.md`（macOS 27.0 arm64；`./target/debug/nio-mate-tauri-poc` PID 82474；`127.0.0.1:17659`；未设置 `POC_OPEN_DEVTOOLS` / `POC_HOLD_OPEN`）
- 操作：在控制 UI 点击 **Renew A (hidden)**、随后 **Renew B (hidden)**；通过控制 UI `Captured logins` / `Page load diagnostics`、`lsappinfo` 前台 App、System Events 窗口列表与 store 磁盘解析读取（未打印完整值）

## Renew A (hidden)

- `Page load diagnostics`：`login-a` started `2026-12-25T01:54:04.270Z`（`https://www.nio.cn/`），无 `finished` 事件（在 `finished` 前已由 cookie-change 捕获）
- 控制 UI `Last outcome — account A`：
  - `result: ok`，`method: cookie-change`，`error: —`
  - `elapsed_ms: 524.573791`，`at: 2026-12-25T01:54:04.364Z`
  - `user_id`: `[redacted: 9 chars, sha256:517cf225d7b0ffdd]`（与登录 A 相同）
  - `expires: 2027-01-01T01:54:04Z`（续期前 `2027-01-01T01:24:11Z`，延长约 30 分钟）
  - `token: 4.0i…[redacted:91 chars]`
  - `history: cookie-change@2026-12-25T01:24:11.170Z`
- Store A 磁盘解析（续期后）：
  - `nio-account-info` domain `.nio.cn`、path `/`、`secure=true`（续期前 false）、`http_only=false`
  - created `2026-12-25T01:54:04Z`；expires `2027-01-01T01:54:04Z`
  - value `[redacted: 538 chars, sha256:f8286665cd804fb3]`；JSON keys 增加 `fellow`, `name`
  - token 长度 91、sha256 `95814f86792f7a32`（与续期前**相同**）
  - 判定：token 未变、expires 延后 → `renewal_change = extended`（按 `src/login.rs::classify_renewal` 谓词人工复核；控制 UI 卡片不显示该字段）
- 不可见/不抢焦点：点击前、点击后 0.8 s / 3.8 s，`lsappinfo front` 均为 `nio-mate-tauri-poc`（主窗口）；System Events 窗口列表始终只有 `NIO Mate Tauri POC — Login & Origin Harness`，未出现可见 `login-a` 窗口
- 背景节流：沿用自动测试 `login-lifecycle` 10/10 与 `login-lifecycle-hold-open-env` 10/10（`inactiveSchedulingPolicy`、隐藏窗口定时器 tick）；本次人工观察只覆盖不可见/不抢焦点

## Renew B (hidden)

- `Page load diagnostics`：`login-b` started `2026-12-25T01:56:50.681Z`（`https://www.nio.cn/`），无 `finished` 事件
- 控制 UI `Last outcome — account B`：
  - `result: error`，`method: timeout`，`error: 官网响应超时，请稍后重试`
  - `elapsed_ms: 30000.630125`，`at: 2026-12-25T01:57:20.283Z`
  - `user_id: —`，`expires: —`，`token: —`
  - `history: cookie-change@2026-12-25T01:32:37.268Z`
- Store B 磁盘解析（续期尝试后）：`nio-account-info` 未变化（created `01:32:37Z`、expires `2027-01-01T01:32:37Z`、value sha256 `e05544150bf7a7a4`、token sha256 `eb75ce5f7d7ced0c`）
- 不可见/不抢焦点：点击前、点击后 0.8 s / 3.8 s，前台 App 均为 `nio-mate-tauri-poc`；窗口列表始终只有主窗口
- 说明：`nio-probe` 在真实首页 20 s 内未收到 `on_page_load Finished`，隐藏续期的 8 s settle 只在 `finished` 后开始；B 本次以 30 s deadline 超时结束，这是 POC 的真实行为（§6.6 已预期）。A 在 `finished` 前已由 cookie-change 捕获，B 未发生 cookie 变化

## 观察限制

- 隐藏续期窗口内置 Inspector 不可检查；Safari Develop 菜单附加未做运行时验证；本次只通过控制 UI、窗口列表、前台 App 与 store 磁盘解析观察

## 状态

- L7 真实部分：Renew A 捕获到真实站点异步续期（cookie-change，extended），窗口不可见/不抢焦点；Renew B 超时如实记录
- R6 整体仍 FAIL/部分（账号级文案 `官网暂未签发新凭据` / `官网会话需要重新登录`、`lastRenewedAt` 未实现；超时文案 `官网响应超时，请稍后重试` 已观察到）
- 未据此修改 `evidence/results.json`；待 §6.7–§6.9 完成后统一回填（§6.13）
