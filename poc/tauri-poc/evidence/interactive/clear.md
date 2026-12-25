# 清空 / 取消（R5 交互复核）— 交互证据

- 时间：2026-12-25 10:16–10:29 CST
- 机器/二进制/端口：macOS 27.0 arm64；`./target/debug/nio-mate-tauri-poc` PID 61336（`POC_OPEN_DEVTOOLS=1`、`POC_HOLD_OPEN=1`）；`127.0.0.1:17659`
- Store：A = `79792360-8720-5926-ae16-02009e82ee7a`；B = `2b95be6d-e324-5849-a95d-f0608c4c837b`

## Clear A

- R9 注入前（Store A 有真实登录 A cookie + 站点 cookie）：`cleared store A: 7 records, 13 cookies deleted, 0 remaining`；`Cookies/` 目录为空
- R9 注入后（Store A 有注入 cookie + 页面加载后的站点 cookie）：`cleared store A: 7 records, 12 cookies deleted, 0 remaining`；`Cookies/` 目录为空
- 另一 store 未受影响：两次 Clear A 后 Store B `nio-account-info` 仍在（created `2026-12-25T01:32:37Z`、expires `2027-01-01T01:32:37Z`、value `[redacted: 515 chars, sha256:e05544150bf7a7a4]`、token `4.0P…[redacted:91 chars]`）
- 清除后可续期状态：`Renew A (hidden)` → `login_start failed: 没有可续期的会话：请先登录该账号或注入测试 token`（内存 `saved` 已清）

## Cancel active

- 无活动登录时：`Cancel active` 按钮为 disabled，点击无操作（状态未变，无报错）
- 有活动登录窗口时的 `Cancel active` 未在本次交互中执行（R9 的 hold-open 窗口由 5 分钟交互 deadline 结束，以 `method: cookie-change`、`ok: true` 完成）

## 限制

- 控制 UI 不提供 localStorage / IndexedDB 回读；本次交互只记录 cookie 表 / 状态消息 / 另一 store 未变，不声称手工验证了 localStorage
- 自动证据 `cookie-clear` 14/14 覆盖合成 localStorage / IndexedDB / CacheStorage 与默认 store 隔离（沿用，未在本次交互重跑）
