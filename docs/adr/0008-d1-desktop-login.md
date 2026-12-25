# ADR 0008：D1 桌面登录架构（WKWebView vs Chromium sidecar）

> 决策：D1（桌面登录：WKWebView vs Chromium sidecar） · 状态基线：`feat/tauri-poc @ 6929cbf` + Phase 2 POC 证据 · 日期：2026-12-24

## Status（状态）

**Proposed（草案，未裁决）**。2026-12-25 已执行真实账号交互闸门（证据见 `poc/tauri-poc/evidence/interactive/d1-summary.md`）：A1、L2、P3、L7、R1 通过；R9 首次以 `token` 字段注入失败（站点不认），修复为 `access_token` 后复验通过（站点显示 `我的账号` 并刷新 cookie）；P1/P2/P4/P5、A2–A4、T2 仍未完整记录。已执行的登录闸门无 FAIL；若剩余项补齐且无 FAIL，按 §2 决策树选择 WKWebView（仍需补齐 R3/R4/R8 事务、A5–A7 或明确仅用 WebView 登录、会话加密、bridge 等）；sidecar 预算/签名 FAIL，若出现任一 FAIL 则保留 Electron 登录 helper 或重新评估（待用户裁决）。

## Context（背景）

- 迁移计划 §7.3 规定登录与 Cookie 闸门：独立 data store 加载 `https://www.nio.cn/`、枚举 HttpOnly Cookie 并解析 `nio-account-info`、重启可读、刷新区分 rotated / extended / unchanged；短信 / 密码 / 网易验证码 / 同盾 Black-Box 在 WKWebView 中可用并被服务端接受；两账号轮换、清空单分区、失败不破坏旧账号、立即退出持久化；隐藏续期跨日稳定；原生登录网关与 `seedSiteCookie` / `SavedLogin.token` 注入；导航 / 第三方域 / popup / 下载 / 权限策略不误伤验证组件。
- §7.3 闸门：**登录 / 续期 / Black-Box 任一 FAIL → 桌面采用 Chromium sidecar**（若 sidecar 打包 / 签名预算也不通过，则重新评估保留 Electron 作为登录 helper）；禁止为了“纯 Tauri”牺牲登录可靠性。
- §13 D1 建议：以 Phase 2 PASS / FAIL 为准；并行验证 sidecar 打包 / 签名 / 体积预算，默认准备回退；截止点为 Phase 2 结束。
- Phase 2 POC 已实现 WKWebView 登录 / cookie 子系统与合成自动测试（`poc/tauri-poc/`），并完成 Chromium sidecar 预算测量（`notes/sidecar-budget.md`、`evidence/sidecar-budget.json`）。验证总表见 `poc/tauri-poc/REPORT.md` 与 `evidence/results.json`（round-4 文档/证据对账 + 2026-12-25 交互闸门回填，`generated_at_utc: 2026-12-25T03:09:36Z`；round-3 全量重跑证据保留；70 行矩阵计数：**PASS 19 / PENDING_USER 9 / FAIL 42 / BLOCKED 0**；`cargo test` 35 passed / 0 failed；debug 33,378,512 B / release 13,977,328 B，mtime 2026-12-24T21:13:40Z / 21:13:55Z，rustc/cargo 1.100.1）。round-4 新增：O3 忙端口回退（dummy listener 占用 17659 → 随机端口 63737，`used_preferred=false`，9/9）与 R9 debug-only `POC_HOLD_OPEN=1` 保持窗口打开路线（`hold-open-check` debug 6/6、release 3/3）；R9 真实检索/注入仍未执行，保持 PENDING_USER。
- 关键限制：本机 macOS 27.0（arm64），`tauri 2.13.1` / `wry 0.58.2`；无 Tauri CLI、无 Developer ID 证书；真实 NIO 账号交互测试于 2026-12-25 部分执行（A1/L2/P3/L7/R1/R9 PASS；R9 首次以 token 字段注入失败、修复为 access_token 后复验通过；P1/P2/P4/P5、A2–A4、T2 未完成）；POC 未实现原生登录网关、账号轮换事务、`BrowserLoginProvider` 与完整 IPC bridge。

## Decision（决策）

### 1. 当前证据结论：不足以裁决（明确声明）

自动化验证证明 WKWebView 侧的**平台能力**可行（隔离 data store 含 localStorage/IndexedDB/CacheStorage 清空、Cookie 读写 / 清空 / 注入、`parseWebLogin` 语义、导航 / popup / 下载 / 权限守卫、隐藏续期状态机与 rotated/extended/unchanged 分类、登录窗口**业务 IPC 全部被 ACL 拒绝**——Tauri/wry 引导脚本仍注入 `window.__TAURI_INTERNALS__`，但所有业务 `invoke` 被拒，POC 不加 shim/初始化脚本），但**真实 NIO 站点是否接受 WebKit 登录（尤其网易验证码与同盾 Black-Box 服务端接受度）完全未验证**。因此当前不能选择 WKWebView，也不能宣称 sidecar 已可行（sidecar 预算闸门当前 FAIL、公证未测、provider 未实现）。

### 2. 决策树（待交互闸门完成后执行）

```
真实 NIO 交互登录闸门（G2 P1–P5、G3 A1–A4、G4 L2/L7 真实部分、R1、R6 真实子项、R9）
├─ 全部 PASS（登录 / 续期 / Black-Box 均被服务端接受）
│   └─ 选择 WKWebView 作为桌面登录 provider（前提：补齐 R3/R4/R8 事务、A5–A7 原生网关或决定仅用 WebView 登录、
│      会话加密、bridge/shim 等 Phase 5 工作；保留 sidecar 作为仅当后续出现 FAIL 时的回退）
└─ 任一 FAIL（登录 / 续期 / Black-Box 任一被拒或不可用）
    └─ 按迁移计划 §7.3 采用 Chromium sidecar 作为登录 provider
        ├─ sidecar 预算 / 签名可接受（见 ADR 0010 裁决：体积 / RSS 阈值与口径、Developer ID 公证方案）
        │   └─ 实现 sidecar（S5 BrowserLoginProvider、独立 parseWebLogin、IPC-only cookies、
        │      隐藏 / offscreen 续期、Black-Box、环境清理、0600 socket 或长度前缀 stdio）
        └─ sidecar 预算 / 签名不可接受（如无法满足预算或无法公证分发）
            └─ 保留 Electron 作为登录 helper 一个发布周期，或重新评估预算 / 分发方式
               （不得为“纯 Tauri”牺牲登录可靠性）
```

> **2026-12-25 闸门更新**：真实闸门已部分执行——A1/L2/P3/L7/R1/R9 PASS（R9 首次以 `token` 字段注入失败，修复为 `access_token` 后复验通过）；P1/P2/P4/P5、A2–A4 未完成。已执行项无 FAIL；若剩余项补齐且无 FAIL，按本决策树选择 WKWebView；若出现任一 FAIL，进入 sidecar 分支，而 sidecar 预算/签名 FAIL（S1/S2/S5 FAIL、hardened-runtime ad-hoc 启动 FAIL、公证未测）→ 保留 Electron 登录 helper 或重新评估，待用户裁决。证据：`poc/tauri-poc/evidence/interactive/d1-summary.md`。

补充规则：

- **实现缺口 FAIL ≠ 实时闸门 FAIL**：当前 G1–G4 中不可由真实账号关闭的 FAIL 是 POC 范围实现缺口（L4 macOS 14/<14 未测、L6 轮询而非 observer、A5/A6/A7 原生网关与 Black-Box 获取未实现、R3/R4/R8 轮换事务未实现、R6 账号级文案/`lastRenewedAt`/NioSession 未实现、R7 无自动续期调度器、S4/S5 sidecar 验收与 provider 未实现），它们**不是** WKWebView 被 NIO 拒绝的实测结果，不能据此直接判 WKWebView 失败；但补齐前也不得把 D1 判为 PASS。R7 无调度器、无法由真实账号关闭，**不在**真实交互登录测量清单内。
- **不预设“纯 Tauri”**：若 WKWebView 实时闸门 FAIL，直接进入 sidecar 分支；若 sidecar 预算 / 签名也不通过，按迁移计划允许的 Electron helper 或重新评估预算处理，不强行上线。
- **回退触发条件**：任一实时登录 / 续期 / Black-Box 闸门 FAIL、或 POC 无法实现的关键行为（如真实 `nio-account-info` 解析、隐藏续期在真实账号上稳定、失败不破坏旧账号、token 注入登录）在补齐后仍 FAIL，均触发 sidecar。跨日自动续期（R7）在实现自动续期调度器后另行验证，不列入当前实时闸门清单。
- **验证与裁决分离**：在真实闸门完成前，`results.json` 中 D1 / S6 保持 PENDING_USER / FAIL；本 ADR 转为 Accepted 时须附真实交互证据路径与最终选择理由。

### 3. 自动化证据摘要（round-4 更新 2026-12-24 20:50–21:20Z；round-3 全量重跑证据保留；binaries built 2026-12-24T21:13:40Z / 21:13:55Z）

**G1–G4 与 S1–S4 汇总（D1 验收要求；与 `evidence/results.json.matrix` 一致）**

| 组 | 行状态汇总 | 组结论（输入） |
|---|---|---|
| G1 Cookie / data store | L1 PASS、L2 PASS、L3 PASS、L4 FAIL、L5 PASS、L6 FAIL、L7 PASS、L8 PASS、L9 PASS | **非 PASS**：核心 L1/L2/L3/L5/L7/L8/L9 PASS（L2/L7 真实账号部分 2026-12-25 通过）；L4（macOS 14 未测）与 L6（250 ms 轮询非 observer）为部分验证 FAIL |
| G2 官网加载 / WebKit | P1/P2/P4/P5 PENDING_USER、P3 PASS、P6 PASS | **非 PASS**：导航守卫 P6 与 P3（UA 被服务端接受）PASS；P1/P2/P4/P5 仍未完整记录（截图/域清单/Console/TLS） |
| G3 认证与 Black-Box | A1 PASS、A2/A3/A4 PENDING_USER、A5/A6/A7 FAIL | **非 PASS**：A1 短信登录 PASS；A2 密码登录未执行；A3 网易滑块未触发（SMS 登录无滑块）；A4 登录未被 Black-Box 拒绝但 Black-Box 非空未直接观察；原生网关/设备/临时 Black-Box 分区未实现（A5–A7 FAIL） |
| G4 持久化、轮换、续期、事务、注入 | R1 PASS、R2 PASS、R3 FAIL、R4 FAIL、R5 PASS、R6 FAIL、R7 FAIL、R8 FAIL、R9 PASS、R10 PASS | **非 PASS**：R2/R5/R10 合成 PASS；R1 真实登录重启存活 PASS；R9 真实注入 PASS（修复为 `access_token` 字段后站点显示 `我的账号` 并刷新 cookie）；R3/R4/R6/R7/R8 为实现缺口 FAIL（R6 真实子项已记录） |
| S1 Sidecar 打包布局与体积 | FAIL | 默认 payload 684.11 MB / 297.19 MB zip 超 600/250 MB；trimmed Chromium-only 484.49 MB / 206.63 MB 有条件 PASS；未从捆绑资源运行 |
| S2 Sidecar RSS 与生命周期 | FAIL | offscreen-headed idle 903.87 MB / loaded 959.3 MB；headless-shell 390.07 MB idle（FAIL 300 MB）/ 436.32 MB loaded（PASS 450 MB）；env 清理 / 0600 socket / 长度前缀 stdio 未实现 |
| S3 Sidecar 签名 / 公证布局 | PASS | 13 项嵌套优先 ad-hoc 签名 verify rc 0；稳定 designated requirement verify rc 0；`spctl` rc 3；hardened-runtime ad-hoc 启动 FAIL；公证未测（UNKNOWN） |
| S4 Sidecar 隐藏续期 / Black-Box 服务端接受度 | FAIL | 无 `BrowserLoginProvider`（S5 FAIL）；本地页面 launch 模式通过（JS/canvas/WebGL、launch 245.6–700.9 ms、page ready 73.8–171.3 ms）；本地页面纯 Node 同盾探针 2296 ms（首测 1428 ms，非服务端接受）；真实隐藏续期/服务端接受度不可执行 |

### 3.1 按行证据（当前）

| 组 / 行 | 状态 | 摘要 | 证据 |
|---|---|---|---|
| G1 L1 | PASS | 隔离非默认 store；可见交互登录窗口运行时内省（`show=true`，window_visible/key/main=true、app_is_active=true、1200×825、styleMask 32783、policy raw 2、is_inspectable=true、user_scripts_count=9、devtools_open=false）与隐藏窗口内省（visible=false）；无 preload/Node globals；Electron webPreferences 对应（`window.webkit.messageHandlers=[]`）；store A/B 隔离 | `login-capture`、`cookie-js-http`、`cookie-clear`、`login-lifecycle`、`cargo test` |
| G1 L2 | PASS | 合成枚举 / 解析 PASS（26/26 + 9/9）；真实 A/B `nio-account-info` 经 `getAllCookies` 枚举并由 `parseWebLogin` 解析（2026-12-25） | `cookie-js-http`、`cookie-inject`、`evidence/interactive/login-a.md`、`login-b.md` |
| G1 L3 / L8 / L9 | PASS | 26 条冻结向量、域矩阵、`seedSiteCookie` 往返、边界与 JWT 宽松解码全部通过（**35 passed / 0 failed**）；cookie-inject 9/9 | `cargo test`、`cookie-inject` |
| G1 L4 | FAIL | macOS 27.0、tauri 2.13.1、wry 0.58.2、`WKWebsiteDataStore.dataStoreForIdentifier:`、最低 14.0；macOS 14 最低版本与 <14 分支未执行 | `environment.log`、`cookie-js-http`、`ui-commands` |
| G1 L5 | PASS | 固定 UUID A=`79792360-8720-5926-ae16-02009e82ee7a`、B=`2b95be6d-e324-5849-a95d-f0608c4c837b`，跨进程一致 | `cargo test`、`cookie-js-http`、`cookie-clear`、`cookie-rotation`、`cookie-inject` |
| G1 L6 | FAIL | JS / HttpOnly 区分、快照差分捕获；removed-cookie 运行时测试 PASS（外部 deleteCookie 后 1200 ms 轮询窗口无捕获）；采用 250 ms 轮询而非 `WKHTTPCookieStoreObserver`（不报告 removed 事件） | `cookie-js-http`、`login-capture`、`cargo test` |
| G1 L7 | PASS | 合成隐藏续期（round-4 刷新日志）rotation/extended/unchanged、隐藏窗口不可见/不抢焦点、active-app 基线；真实站点 Renew A hidden 捕获 cookie-change extended（token 不变，expires 01:24:11Z→01:54:04Z，elapsed 524.6 ms），Renew B hidden 30 s timeout 如实记录（2026-12-25） | `login-lifecycle`、`login-capture`、`evidence/interactive/renew.md` |
| G2 P6 | PASS | 导航守卫精确匹配 Electron 示例；6 次不允许导航（含 302 evil）阻断；同源 302 允许；popup 拒绝；`nio-probe` 真实站点仅 `about:blank` 被阻断 | `cargo test`、`cookie-js-http`、`nio-probe` |
| G2 P1–P5 | P3 PASS；P1/P2/P4/P5 PENDING_USER | P3：未设 UA 覆盖（WKWebView 默认 UA；UA-CH 缺失已记录），A/B 登录均被服务端接受；P1/P2/P4/P5：登录流程可用、无报错、无滑块，但缺登录页截图/网络日志、完整域清单、Console 错误与逐域 TLS/ATS 记录 | `nio-probe`、`evidence/interactive/login-a.md` |
| G3 A1–A4 | A1 PASS；A2/A3/A4 PENDING_USER | A1：短信验证码收到、登录成功、有效 `nio-account-info`（outcome ok / cookie-change / 47916.7 ms）；A2 密码登录未执行；A3 网易滑块未出现（未触发）；A4 登录未被 Black-Box 拒绝，但 Black-Box 非空未直接观察 | `evidence/interactive/login-a.md` |
| G3 A5 | FAIL | 原生登录网关（`requestLoginCode` / `loginWithSms` / `loginWithPassword` / `hashPassword` / pepper / hybrid OAEP）未实现，无 mock 对等；真实账号无法调用不存在的网关（A1/A2 WebView 登录不等价） | `README.md`、`src/` 检查 |
| G3 A6 / A7 | FAIL | `login-device.json` 与临时 `mystery-box` 分区 Black-Box 未实现 / 未测（POC 范围外） | `src/` 检查、`README.md` |
| G4 R2 / R5 / R10 | PASS | 6 组持久化 set/verify：set exit 137（真实 SIGKILL，kill 后阻塞直至送达），verify 4/4，cookie 观测 181.1–188.8 ms；清 A 后 8 次空读、cookies + localStorage + IndexedDB + CacheStorage 均空、B 存储与 default 完好；分区映射单测通过（**35 passed**） | `cookie-persist-*`、`cookie-clear`、`cargo test` |
| G4 R1 | PASS | 合成持久化 PASS；真实 A/B 登录经托盘 Quit 重启后 cookie 属性与 value/token sha256 前缀逐项一致；重启后内存 `saved` 为空（预期） | `cookie-persist-*`、`evidence/interactive/persist.md` |
| G4 R3 / R4 / R8 | FAIL | 分区选择与隔离子项 PASS（`cookie-rotation` 7/7）；轮换事务（登录前清空新 store、commit 顺序、`SavedLogin.partition`、失败回滚、`interacting` 锁）未实现；真实账号可做两账号 + Store A/B 隔离子项，不提升整行 | `cookie-rotation`、`cargo test`、`README.md` |
| G4 R6 | FAIL | 合成生命周期 PASS（`login-lifecycle` 10/10，round-4 刷新）：`renewal_change` = rotated / extended / unchanged / missing（timeout 与 cancel 为 null）；active-app 隐藏续期不抢焦点；timeout 1684.4 ms、cancel 593.8 ms；`POC_HOLD_OPEN=1 POC_OPEN_DEVTOOLS=1` 下仍 10/10；账号级状态文案 `官网暂未签发新凭据` / `官网会话需要重新登录`、`lastRenewedAt`/rejected、NioSession 层未实现；真实账号 live extended-expiry 未执行 | `login-lifecycle`、`login-lifecycle-hold-open-env`、`cargo test` |
| G4 R7 | FAIL | 无自动续期调度器（仅手动 `Renew A/B (hidden)`；无 NioSession 60 s 循环 / fetch log `蔚来官网已更新会话` / 账号级状态文案）；不可由真实账号测试，**不在交互测量清单** | `src/control_ui.html`、`src/login.rs`、`src/account.rs`、`README.md` |
| G4 R9 | PASS | 自动注入 PASS（`cookie-inject` 9/9；`ui-commands` 10/10；hold-open-check 6/6 debug、3/3 release）；真实注入首次以 `token` 字段失败（站点不认），修复 `seed_cookie_json` 为 `access_token` 后复验：回读 `.nio.cn`、`/`、Secure、SameSite=Lax、7 天、`httpOnly=false`，hold-open Login A 页头显示 `我的账号` 及账户下拉（`专属顾问`/`账号信息`/`试驾信息`），站点刷新 cookie（keys 增加 `name`）；outcome ok / cookie-change / 129836.3 ms | `evidence/interactive/inject.md`、`hold-open-check` |
| G5 S1 / S2 | FAIL | 默认 payload 684.11 MB / 297.19 MB zip 超 600/250 MB；trimmed 484.49 MB / 206.63 MB 有条件 PASS；未从捆绑资源运行；offscreen-headed idle RSS 903.87 MB / loaded 959.3 MB（FAIL）；headless-shell idle 390.07 MB（FAIL）/ loaded 436.32 MB（PASS）；env 清理 / 0600 socket / 长度前缀 stdio 未实现 | `sidecar-budget-rerun.json` |
| G5 S3 | PASS | 13 项嵌套优先 ad-hoc 签名 verify rc 0；稳定 designated requirement verify rc 0；`spctl` rc 3；hardened-runtime ad-hoc 启动 FAIL；公证未测/UNKNOWN | `sidecar-budget-rerun.json` |
| G5 S4 | FAIL | 无 `BrowserLoginProvider`（S5 FAIL）；本地页面 launch 模式通过；真实隐藏续期与 Black-Box 服务端接受度不可执行 | `sidecar-budget-rerun.json` |
| G5 S5 / S6 | FAIL | `BrowserLoginProvider` 契约未实现；D1 ADR 尚未裁决（本 ADR 及 ADR 0010–0013 均为 Proposed） | `sidecar/`、`docs/adr/` |

### 4. 确切缺失测量（做出最终决定前必须补齐）

1. **真实 NIO 交互登录（P1–P5、A1–A4、L2/L7 真实部分）**（2026-12-25 部分完成：A1/L2/P3/L7 PASS；P1/P2/P4/P5、A2–A4 未完成）：按 `poc/tauri-poc/REPORT.md` §6 执行；记录登录表单截图、完整第三方域清单、JS/CSP/iframe/storage 错误原文、TLS/ATS 异常、UA 与 UA-CH 观察、短信 / 密码 / 网易验证码 / 同盾 Black-Box 服务端接受结果、真实 `nio-account-info` 枚举与解析字段、隐藏续期 `method` / `elapsed_ms` / `renewal_change`（rotated/extended/unchanged）与窗口不可见/不抢焦点观察。
2. **真实持久化 / 续期 / token 注入（R1、R6 真实子项、R9 真实部分）**（2026-12-25 部分完成：R1 PASS、R6 真实子项已记录、R9 PASS（修复注入字段后））：真实登录跨正常退出/重启存活；真实隐藏续期与 live extended-expiry 观察；真实 token 注入后请求携带 cookie 且站点视为已登录（R9 的 token 检索/注入程序已可由 debug `POC_OPEN_DEVTOOLS=1 POC_HOLD_OPEN=1` 保持窗口打开后执行，见 REPORT §6.8；在用户实际执行前 R9 保持 PENDING_USER）。**R7 无自动续期调度器、无法由真实账号关闭，不在本清单**（见 matrix R7 FAIL）；两账号轮换与 Store A/B 隔离子项可记录，但 R3 在实现轮换事务前保持 FAIL。
3. **缺失实现后的复测**：原生登录网关（A5–A7）、账号轮换事务（R3/R4/R8）、自动续期调度器与 `SavedLogin` / `NioSession` 续期状态机、账号级状态文案 `官网暂未签发新凭据` / `官网会话需要重新登录`、`lastRenewedAt`/rejected（R6/R7）。
4. **Sidecar 分支所需**：`BrowserLoginProvider` 契约与测试（S5）；从捆绑资源运行且不依赖系统 Node / Chromium（S1）；隐藏 / offscreen 窗口在 Dock / Mission Control / Cmd+Tab 不可见且不抢焦点（S4）；sidecar 中真实登录 / 续期 / Black-Box 服务端接受度（S4，当前 FAIL）；预算指标与阈值裁决（见 ADR 0010）；Developer ID + hardened runtime + 公证（见 ADR 0011/0010）。
5. **macOS 最低版本行为**：在 macOS 14 上构建/运行并在 macOS 13（<14）上验证拒绝 / 回退行为（本机 macOS 27 无法执行该分支；L4 FAIL）。
6. **通知点击（F1，跨组）**：Phase 2 降级决策见 `docs/adr/0013-f1-notification-degradation.md`（Proposed，待批准）；批准前 F1 保持 FAIL/DEFERRED，实现与验证未完成。

## Consequences（影响）

- **在真实交互闸门完成前**：WKWebView 与 sidecar 两条路线都必须保持可评估状态；不将 `results.json` 的 PENDING_USER / FAIL 行改为 PASS；不开始把登录实现锁定为单一方案。
- **若选择 WKWebView**：可复用 POC 已实现的隔离 store、轮询捕获、`parseWebLogin` 移植、导航守卫与隐藏续期状态机；需补齐轮换事务、原生网关（或决定仅使用 WebView 登录）、会话加密、同步 shim / IPC bridge，并在 Phase 5 验证真实站点续期、跨日稳定性与 macOS 14+ 最低版本；WebKit 与 Chromium fingerprint / UA-CH 差异仍是持续风险，需保留 sidecar 回退预案。
- **若选择 Chromium sidecar**：桌面壳可保持 Tauri，但需新增 Node + `playwright-core` + Chromium 资源（体积 / RSS 预算见 ADR 0010）、独立 provider 与 IPC-only cookie 传输、隐藏窗口与真实站点验收、Developer ID 签名与公证流程；Tauri `externalBin` 不支持 `.app`，Chromium 需作为资源打包并嵌套签名；sidecar 预算当前按书面阈值 FAIL，若不能接受则按迁移计划保留 Electron 登录 helper 或重新评估预算。
- **若走 Electron helper 过渡**：可最大化登录可靠性，但需保留 Electron 运行时与桌面双栈，增加维护与打包成本；必须在 Phase 5/6 重新收敛。
- 本 ADR 转为 Accepted 时，需同步更新 `docs/contracts/README.md` 决策表、`docs/architecture-roadmap.md`、迁移计划 §13 与 `poc/tauri-poc/REPORT.md` / `evidence/results.json` 的 D1 / S6 行。

## Related（关联）

- [ADR 0009：D2 桌面前端 origin](0009-d2-desktop-origin.md)
- [ADR 0010：D1 Chromium sidecar 预算](0010-d1-chromium-sidecar-budget.md)
- [ADR 0013：F1 通知点击降级决策（Proposed）](0013-f1-notification-degradation.md)
- [desktop-spec.md](../../poc/tauri-poc/notes/desktop-spec.md)（§2 登录窗口与网站会话、§8 验证矩阵、§10 证据要求）
- [tauri-api.md](../../poc/tauri-poc/notes/tauri-api.md)（§3 data store、§5 cookie、§7 origin / capability）
- [build-core.md](../../poc/tauri-poc/notes/build-core.md)、[build-tray.md](../../poc/tauri-poc/notes/build-tray.md)、[sidecar-budget.md](../../poc/tauri-poc/notes/sidecar-budget.md)
- [REPORT.md](../../poc/tauri-poc/REPORT.md)、[results.json](../../poc/tauri-poc/evidence/results.json)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§5 Phase 2、§7.3 登录与 Cookie 闸门、§13 D1）
