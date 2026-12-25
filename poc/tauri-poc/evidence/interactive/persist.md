# 重启持久化（R1 真实部分）— 交互证据

- 时间：2026-12-25 10:08–10:11 CST
- 机器/二进制/端口：macOS 27.0 arm64；`./target/debug/nio-mate-tauri-poc`；`127.0.0.1:17659`
- 退出前进程：PID 82474（未设置 `POC_OPEN_DEVTOOLS` / `POC_HOLD_OPEN`）
- 退出方式：控制 UI 主窗口保持打开，托盘图标（`N 蔚来`，菜单栏 x≈2720）右键菜单 → **Quit**；旧进程 82474 退出
- 重启进程：PID 61336，`Fri Dec 25 10:08:39 2026` 启动，环境带 `POC_OPEN_DEVTOOLS=1`、`POC_HOLD_OPEN=1`（用户启动；与 §6.7 的“同一二进制”一致，仅多出两个 debug-only 诊断变量）

## 退出前 cookie（磁盘解析）

| Store | created | expires | value | token |
|---|---|---|---|---|
| A | `2026-12-25T01:54:04Z` | `2027-01-01T01:54:04Z` | `[redacted: 538 chars, sha256:f8286665cd804fb3]` | `4.0i…[redacted:91 chars]` sha256 `95814f86792f7a32` |
| B | `2026-12-25T01:32:37Z` | `2027-01-01T01:32:37Z` | `[redacted: 515 chars, sha256:e05544150bf7a7a4]` | `4.0P…[redacted:91 chars]` sha256 `eb75ce5f7d7ced0c` |

## 重启后观测（10:10 CST）

- Store A `nio-account-info`：domain `.nio.cn`、path `/`、`secure=true`、`http_only=false`、created `2026-12-25T01:54:04Z`、expires `2027-01-01T01:54:04Z`、value `[redacted: 538 chars, sha256:f8286665cd804fb3]`、token `4.0i…[redacted:91 chars]` sha256 `95814f86792f7a32`、user_id `[redacted: 9 chars, sha256:517cf225d7b0ffdd]` —— 与退出前**逐项一致**
- Store B `nio-account-info`：domain `.nio.cn`、path `/`、`secure=true`、`http_only=false`、created `2026-12-25T01:32:37Z`、expires `2027-01-01T01:32:37Z`、value `[redacted: 515 chars, sha256:e05544150bf7a7a4]`、token `4.0P…[redacted:91 chars]` sha256 `eb75ce5f7d7ced0c`、user_id `[redacted: 9 chars, sha256:af4c4515d856c704]` —— 与退出前**逐项一致**
- 控制 UI `Captured logins`：`Last outcome — account A` / `account B` 均显示 `no login captured yet`（内存 `saved` 登录已丢失，符合预期）
- 控制 UI `Page load diagnostics`：`nav_allowed=0`、`nav_blocked=0`、`new_window_denied=0`、`download_denied=0`、`permission_denied=0`，`No page load events recorded yet.`
- 点击 **Renew A (hidden)**：`login_start failed: 没有可续期的会话：请先登录该账号或注入测试 token`（预期前置错误，不是持久化失败）

## 结论

- R1 真实部分：正常退出（托盘 Quit）后重启，真实 `nio-account-info` 在 Store A / B 均存活，属性与值哈希一致，`parsed login` 可解析 → 通过
- 内存态登录未持久化（重启后 `saved` 为空）属 POC 设计（无会话文件），如实记录
