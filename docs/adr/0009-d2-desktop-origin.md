# ADR 0009：D2 桌面前端 origin（本地 HTTP 同源 vs 自定义协议）

> 决策：D2（桌面前端 origin：本地 HTTP 同源 vs Tauri 自定义协议） · 状态基线：`feat/tauri-poc @ 6929cbf` + Phase 2 POC 证据（round-4 更新，`generated_at_utc: 2026-12-25T00:28:07Z`；round-3 全量重跑证据保留；矩阵 PASS 13 / PENDING_USER 15 / FAIL 42 / BLOCKED 0） · 日期：2026-12-24

## Status（状态）

**Proposed（草案，待评审）**。建议采用**本地 HTTP 同源 + 按实际端口的精确 origin runtime capability**（不使用 `http://127.0.0.1:*` wildcard）；需完成下方“缺失测量 / 待办”后转为 Accepted。

## Context（背景）

- 迁移计划 §13 D2 建议：优先本地 HTTP 同源，最少改动；POC 验证 capability 安全；截止点为 Phase 2。
- `notes/desktop-spec.md` §5.4 要求：主窗口 URL `http://127.0.0.1:<port>/`（首选 17659，`EADDRINUSE` 时回退 OS 随机端口）；面板 URL `http://127.0.0.1:<port>/tray.html`；应用服务器绑定 `127.0.0.1` 并校验 `Host` / `Origin`；capability 必须列出**精确** remote origin（**禁止** `http://127.0.0.1:*` wildcard）给主窗口 label 与面板 label；由于 Tauri capability 在编译期静态解析，随机回退端口会破坏静态精确 origin，POC 必须显式测试 O3 并记录策略；不得静默发布 wildcard。
- 自定义协议（`tauri://` 或自定义 scheme）对比（O5）：评估相对 `fetch`、cookies、CSP、`canvas.getImageData`、Leaflet、dnd-kit 与 capability / IPC；自定义协议改变 origin，相对 `/api` fetch 需要改写 / CORS，cookie 行为不同；只有通过全部 O1/O5 检查且简化 capability 安全时才选择，否则保留本地 HTTP。
- 登录 WebView origin 为 `https://www.nio.cn/`，不授予任何业务 capability、POC 不注入 shim 或初始化脚本；Tauri/wry 仍向每个 webview 注入引导脚本，`window.__TAURI_INTERNALS__` 存在，但登录窗口的所有业务 `invoke` 被 ACL 拒绝（O4；详见 `notes/desktop-spec.md` §1.2/§8 O4）。
- Phase 2 POC 已实现两种 origin 原型与自动测试（`origin-http` 首选端口、忙端口回退与 forced fallback、`origin-custom`、`tray` 面板 IPC、`ui-commands`、`cookie-js-http` 与 `login-capture` 登录业务 IPC 被 ACL 拒绝），证据见 `poc/tauri-poc/evidence/logs/` 与 `evidence/results.json`。

## Decision（决策）

### 1. 建议：保留本地 HTTP 同源作为唯一主窗口 / 面板 origin

- 主窗口与托盘面板继续从本地 `http://127.0.0.1:<port>/`（首选 17659，回退随机端口）加载，沿用既有同源模型：相对 `/api/*` fetch、服务器 `Host` / `Origin` 校验、cookie 域、CSP 与静态资源无需改写。
- **不使用自定义协议作为主窗口 / 面板默认**：`tauri://localhost` 会改变 origin，服务器同源校验（`Origin: tauri://localhost` 或可能 `null`）、相对 API fetch、cookies、CSP 与资源更新方式都需重新设计；且 POC 观察到未知路径行为与 scout 早期记录不一致（见 §2），不能假定其可无缝替代。
- **capability 必须使用精确 origin**：当前 POC 的 `capabilities/app.json` 使用 `remote.urls: ["http://127.0.0.1:*"]`（`windows: ["main","panel"]`，`local:false`）仅为覆盖随机回退端口的 POC 权宜；规格 §5.4 与 O2 明确禁止发布 wildcard。生产实现应在窗口创建前按实际绑定端口调用运行时 `app.add_capability(CapabilityBuilder::new(...).local(false).remote(format!("http://127.0.0.1:{port}")).window("main").permission("core:default").permission("default"))`（scout 已在 `notes/tauri-api.md` §7.5 验证可行，`dynamic-acl` 为默认 feature）；面板同样使用精确 origin 的 runtime capability。运行时 capability 不应放进 `capabilities/` 构建 glob。
- **登录窗口永不被任何 capability 列出**：`login-a` / `login-b` 及 `www.nio.cn` 不匹配任何 remote 规则；`on_navigation` 精确 origin 守卫（面板仅允许 `http://127.0.0.1:<port>`）与 `on_new_window → Deny` 作为独立防线保留。
- **若无法采用 runtime capability**（例如实现或测试证明不可用）：优先保持 17659 强制端口；若仍不可行，只能经新 ADR 显式接受 wildcard 风险，不得静默发布。

### 2. POC 发现（POC findings，round-4 更新；round-3 全量重跑证据保留；2026-12-24 17:29–21:17Z）

| 测试 / 行 | 状态 | 观察 | 证据 |
|---|---|---|---|
| O3 端口回退 | PASS | **忙端口触发已实际执行**：dummy TCP listener 占用 `127.0.0.1:17659`（PID 50051）时，`origin-http` 在未设 `POC_FORCE_PORT_FALLBACK` 下绑定随机端口 **63737**（`used_preferred=false`、`forced_fallback_env=null`），9/9 通过（exit 0）：页面 origin `http://127.0.0.1:63737/`、`invoke ping→pong`、相对 fetch `/api/ping` 200、`Host: 127.0.0.1:63737`、`capability_config_wildcard_matches_bound_origin` 与 `runtime_invoke_on_bound_port_acl_accepted` 均通过；listener 日志显示占用期间 lsof rc 0、前后 rc 1。round-3 保留：首选**端口 17659**（9/9，`used_preferred=true`）、`POC_FORCE_PORT_FALLBACK=1` 端口 **62604**（9/9，`used_preferred=false`）；`tray` 面板在首选端口 **17659** 调 `ping` 成功（28/28）。wildcard capability 覆盖随机端口；精确 origin runtime capability 尚未实现（见下） | `evidence/logs/origin-http-busy-fallback.stdout.json`、`evidence/verification/logs/origin-http-busy-fallback.json`、`origin-http-busy-fallback-listener.log`、`evidence/logs/origin-http.stdout.json`、`origin-http-forced-fallback.stdout.json`、`tray.stdout.json` |
| O4 登录业务 IPC 被 ACL 拒绝 | PASS | `login-a` 在合成 loopback（17659）与真实 `https://www.nio.cn/` 上：`__TAURI_INTERNALS__` 为 object 且 `invoke` 为 function（Tauri/wry 注入 9 个引导脚本；POC 不加 shim/初始化脚本），但 `invokeOk=false`、`appVersionOk=false`；debug 错误 `ping not allowed on window "login-a"...`（仅 `custom` 与 `main`/`panel` 被允许），release 错误 `Command ping not allowed by ACL`；`nioAccount`/`nioTray`/`__TAURI__` 与 preload globals undefined；同时 main / panel `ping` 正常 | `cookie-js-http` 26/26、`login-capture` 12/12、`nio-probe` 2/2、`origin-http` 9/9、`tray` 28/28、release `cookie-js-http` 26/26 |
| O1 本地 HTTP | FAIL（部分代理） | 9/9：origin `http://127.0.0.1:17659`（首选端口），`invoke ping→pong`，相对 fetch 200，canvas 64×64 `getImageData` 2048 不透明像素，合成 drag 事件 5/5；未验证真实 Leaflet tiles/controls、dnd-kit 拖拽、CSP/CORS 错误审计、与 Electron 对比 | `evidence/logs/origin-http.stdout.json`、`src/control_ui.html` |
| O2 capability / sender | FAIL | `capabilities/app.json` 为 wildcard `http://127.0.0.1:*`（非精确 origin）；login 窗口 ACL 拒绝有效；main/panel `ping` 正常；iframe / subframe invoker 矩阵与 §5.3 精确错误未测 | `evidence/logs/origin-http.stdout.json`（`capability`）、`cookie-js-http.stdout.json`（26/26）、`capabilities/app.json` |
| O5 自定义协议 | FAIL（部分代理） | 5/5：`tauri://localhost/custom.html`，`location.origin='tauri://localhost'`，invoke `pong`，相对 fetch 200（从嵌入资源 `custom-data.json`），canvas 非空，5 次 drag 事件；未知路径 `/api/missing` → **500 `asset not found: api/missing`**（`text/plain`，未观察到 SPA fallback，与 scout 早期“未知路径回 200 index.html”记录不同）；未验证 cookies、CSP、Leaflet、dnd-kit、capability 对比 | `evidence/logs/origin-custom.stdout.json`、`notes/build-core.md` §3.7 |
| O6 同步 shim | FAIL | 未实现 `window.nioAccount` / `window.nioTray` 同步注入、React 零 diff 验证、`desktop` class、`Desktop` / `TrayPanel` 加载；panel 探针 `nioAccount`/`nioTray` undefined | `tray.stdout.json`、`cookie-js-http.stdout.json` |
| O7 导航 / 外部链接 | FAIL（部分） | 登录窗口守卫已验证（6 次不允许导航含 302 evil 阻断、同源 302 允许、popup / download 拒绝、permission handler 注册）；主窗口 / 面板运行时导航阻断、`window.open` 测试、外部 http/https `shell/openExternal` 未实现或未测（`src/` 无 openExternal/shell） | `cookie-js-http.stdout.json`（26/26）、`src/commands.rs`、`src/tray.rs` |
| O8 bridge 对等 | FAIL（部分） | `ui-commands` 10/10 覆盖 `get_status` / `identity_paths_resolved_readonly` / `inject_token` 脱敏 / `clear_store` / `login_cancel` / 隐藏续期无 prior 错误 / 未知账号拒绝 / `ping`；无 `nio:command` / `nio:data-updated` / `nio:tray:refresh`、unsubscribe、锁语义、`TrayActionResult`、selection payload | `evidence/logs/ui-commands.stdout.json` |
| `tauri-api.md` scout 补充 | [C][R] | `CapabilityBuilder` + `add_capability` 在运行时为端口 18000 添加精确 origin capability，远程页面 `ping` → `pong`、`plugin:app\|version` → `"0.1.0"` 已验证；URLPattern 精确 origin 匹配任意 path/query/hash；`http://*` 不含端口时不匹配 `:port`；`http://localhost:*` 不匹配 `127.0.0.1` | `notes/tauri-api.md` §7.2、§7.5 |

### 3. 决策树（若出现新证据）

- 若后续 O1 / O5 完整对比显示自定义协议在 Leaflet、dnd-kit、cookies、CSP、服务器同源模型上全部通过且确实简化 capability 安全 → 可另立 ADR 改用自定义协议；在此之前保持本地 HTTP。
- 若 runtime 精确 origin capability 在主窗口 / 面板 / 回退端口组合上复验失败 → 优先强制 17659；仍失败则经新 ADR 显式接受 wildcard 风险（不得静默发布）。
- 若应用服务器未来改为仅接受精确 `Origin`（而非当前 `Host` 校验），本地 HTTP 同源天然满足；自定义协议需新增 `tauri://localhost` 白名单，扩大攻击面，进一步支持本地 HTTP。

### 4. 确切缺失测量 / 待办（转为 Accepted 前）

1. **精确 origin runtime capability 复验（O2 / O3）**：在 POC 中把 `capabilities/app.json` 的 wildcard 改为运行时按实际端口 `add_capability` 的精确 origin（main 与 panel 各自），在首选端口、回退端口与 `POC_FORCE_PORT_FALLBACK=1` 下复验 `origin-http` / `tray` / `ui-commands`，并确认 login 窗口仍被 ACL 拒绝、构建期 capability glob 不加载 runtime-only JSON。
2. **完整 O1 对比**：真实 Leaflet tiles / controls、dnd-kit 拖拽、CSP/CORS 错误审计、真实 cookies（含 `Set-Cookie` / `document.cookie`）与 Electron 参考对比。
3. **完整 O5 对比**：自定义协议下 cookies、CSP、Leaflet、dnd-kit、capability、服务器 `Origin` 行为的 PASS/FAIL 矩阵与理由（用于确认“不选自定义协议”的结论有完整证据）。
4. **O2 调用方矩阵**：main / panel / login / 第三方 iframe / subframe 的允许与拒绝矩阵，以及 §5.3 精确错误文案。
5. **O7 / O6 / O8**：主窗口与面板运行时导航守卫、`window.open` 拒绝、外部 http/https 经 shell/opener 打开、同步 shim 注入时序（首脚本前）、`window.nioAccount` / `window.nioTray` 方法 / 事件 / 错误对等；`git diff <baseline> -- src/ apps/web/` 为空。
6. **端口回退路径**（round 3/4 已完成）：17659 空闲时运行 `origin-http` → 9/9，`used_preferred=true`；dummy listener 占用 17659 时（未设 env）→ 9/9，随机端口 63737，`used_preferred=false`，`forced_fallback_env=null`；`POC_FORCE_PORT_FALLBACK=1` → 9/9，端口 62604。精确 origin runtime capability（上方第 1 项）仍未实现。

## Consequences（影响）

- **默认保持本地 HTTP 同源**：现有应用服务器 `Host` / `Origin` 校验、相对 `/api/*` fetch、CSP、静态资源与 cookie 语义无需改动；React 源码零改动（后续通过 initialization script 注入 shim）。
- **capability 收紧**：生产实现不得保留 `http://127.0.0.1:*` wildcard；必须在窗口创建前按实际端口注册精确 origin 的 runtime capability，并保留 `on_navigation` 精确 origin 守卫、`on_new_window → Deny` 与登录窗口不列入任何 capability 的规则。
- **放弃自定义协议作为主 origin 的代价**：前端资源需由本地服务器提供（与 Electron 现状一致），不能仅依赖编译期嵌入资源热更新；若未来需要纯本地 splash / 错误页，可单独为专用 label 使用 `tauri://localhost` 并配置独立 capability（POC 已用 `custom` label 演示）。
- **待办影响**：在精确 origin runtime capability 复验前，O2 / D2 仍按 `results.json` 记录为 FAIL；本 ADR 保持 Proposed，待复验后转为 Accepted 并更新 `docs/contracts/README.md` 决策表、迁移计划 §13 与 POC 报告。

## Related（关联）

- [ADR 0008：D1 桌面登录架构](0008-d1-desktop-login.md)
- [ADR 0010：D1 Chromium sidecar 预算](0010-d1-chromium-sidecar-budget.md)
- [ADR 0013：F1 通知点击降级决策（Proposed）](0013-f1-notification-degradation.md)
- [desktop-spec.md](../../poc/tauri-poc/notes/desktop-spec.md)（§5.4 origin 策略、§8 G7 O1–O8）
- [tauri-api.md](../../poc/tauri-poc/notes/tauri-api.md)（§7.2 URLPattern、§7.3 app ACL、§7.4 行为矩阵、§7.5 动态 capability、§7.6 External vs App）
- [build-core.md](../../poc/tauri-poc/notes/build-core.md)、[build-tray.md](../../poc/tauri-poc/notes/build-tray.md)
- [REPORT.md](../../poc/tauri-poc/REPORT.md)、[results.json](../../poc/tauri-poc/evidence/results.json)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§3.3 进程 / 端口 / 同源、§5 Phase 2、§7.3、§13 D2）
