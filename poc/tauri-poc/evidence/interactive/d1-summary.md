# D1 汇总 — 交互闸门结果（2026-12-25）

- 机器：macOS 27.0 arm64；Tauri 2.13.1 / wry 0.58.2；debug 二进制 `./target/debug/nio-mate-tauri-poc`
- 账号：两个真实 NIO 账号（A、B，user_id 哈希不同）；短信登录；用户报告无滑块、无报错
- 证据：`login-a.md`、`login-b.md`、`renew.md`、`persist.md`、`inject.md`、`clear.md`

## 已执行结果

| 行 | 结果 | 要点 |
|---|---|---|
| A1 | **PASS** | 短信验证码收到并登录成功；Store A 产生有效 `nio-account-info`（`.nio.cn`，7 天，token 91 字符通过正则）；无滑块（`require_captcha` 未触发）；无错误（错误文案路径未触发） |
| L2 | **PASS** | 真实 `nio-account-info` 通过 `getAllCookies` 枚举并由 `parseWebLogin` 解析（A、B 两账号） |
| P3 | **PASS** | 未设置 UA 覆盖（WKWebView 默认 UA；UA-CH 缺失已记录）；A、B 登录请求均被服务端接受 |
| L7 | **PASS** | 真实站点隐藏续期：Renew A 以 cookie-change 捕获（token 未变、到期延后 → extended）；Renew B 30 s timeout 如实记录；窗口不可见、不抢焦点 |
| R1 | **PASS** | 托盘 Quit 正常退出后重启，Store A/B 的 `nio-account-info` 逐项一致存活；重启后内存 `saved` 为空（预期） |
| R9 | **PASS（修复后复验）** | 首次注入（`token` 字段）站点不认；把 `seed_cookie_json` 改为 `access_token` 后复验：注入回读成功（`.nio.cn`、`/`、Secure、SameSite=Lax、7 天、`httpOnly=false`），hold-open Login A 页头显示 **我的账号**（点击出现 `专属顾问` / `账号信息` / `试驾信息` 下拉），站点按已登录处理并刷新 cookie（`name` 字段加入）；outcome ok / cookie-change / 129836.3 ms；见 `inject.md` |
| R3 隔离子项 | 通过（整体 R3 仍 FAIL） | 两账号真实登录 + Store A/B 隔离；轮换事务未实现 |
| R6 真实子项 | 已记录（整体 R6 仍 FAIL） | 隐藏续期 extended + timeout；账号级文案/`lastRenewedAt` 未实现 |
| R5 交互复核 | 已记录 | Clear A 两次均 0 remaining；Store B 未变；清除后 Renew A 报无会话；无活动登录时 Cancel active 为 disabled |

## 未执行 / 未完整记录

- P1：登录组件可用、无报错，但无登录页截图/网络日志
- P2：完整域清单未记录（含 `app.nio.com` 是否出现）
- P4：未逐项检查 JS/CSP/iframe/storage 控制台；无滑块（验证码流程未触发）
- P5：流程无证书错误/弹窗，但未逐域做 openssl/ATS 记录
- A2：密码登录未执行
- A3：网易滑块未出现，未触发
- A4：登录未被 Black-Box 拒绝，但 Black-Box 非空未直接观察
- T2：全屏 Space 视觉子项未执行
- D1：决策行待用户裁决

## 决策输入（按 `REPORT.md` §6.11 / ADR 0008）

- 已执行的登录闸门全部通过：A1、L2、P3、L7、R1、R9（修复注入字段后）均 PASS；P1/P2/P4/P5、A2–A4、T2 未完整记录（非 FAIL）。
- Chromium sidecar 预算/签名闸门 **FAIL**（S1/S2 FAIL；S5 FAIL；hardened-runtime ad-hoc 启动 FAIL；公证未测）。
- 按迁移计划 §7.3 与 §6.11 规则：若剩余登录项补齐且无 FAIL，可按 ADR 0008 选择 WKWebView（仍需补齐 R3/R4/R8 事务、A5–A7 或明确仅用 WebView 登录、会话加密、bridge 等）；若任一剩余项 FAIL，则走 sidecar，而 sidecar 预算/签名 FAIL → 保留 Electron 登录 helper 或重新评估。
- 建议：ADR 0008 保持 **Proposed**，D1 保持 **PENDING_USER**；先补齐 P1/P2/P4/P5、A2–A4、T2 后裁决。
