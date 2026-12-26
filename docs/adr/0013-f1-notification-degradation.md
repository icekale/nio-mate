# ADR 0013：F1 通知点击回调的 Phase 2 降级决策（Proposed）

> 原型目录 `poc/tauri-poc` 已从主线移除；文中引用的原型文件见 Git 历史（提交 `a419701`）。

> 决策：F1（延后桌面等价项：通知点击回调 / `Notification.isSupported()` 守卫） · 状态基线：`feat/tauri-poc @ 6929cbf` + Phase 2 POC 证据（`evidence/results.json`，`generated_at_utc: 2026-12-25T03:09:36Z`；矩阵 PASS 19 / PENDING_USER 9 / FAIL 42 / BLOCKED 0） · 日期：2026-12-24

## Status（状态）

**Proposed（草案，待用户/评审批准）**。本 ADR 记录 Phase 2 计划闸门“托盘 / 通知缺口 → 原生胶水或明确降级 ADR”（迁移计划 §5 Phase 2 闸门）与 desktop-spec §8 F1 验收条款“若原生点击回调不可用，ADR 记录降级”的**降级决策草案**。POC 未实现通知/点击回调，也未执行 Phase 2 点击回调验证；在获得批准并完成实现/验证前，F1 在 `evidence/results.json` 中保持 **FAIL + `DEFERRED:`**，不得改判为 PASS。

## Context（背景）

- 迁移计划 §5 Phase 2 项 8 将“通知点击回调、窗口状态、菜单快捷键、单实例、自启、外部链接白名单、Electron userData → Tauri 数据目录一次性迁移”列为可后置到 Phase 5 的验证项（“可后置，见 Phase 5”）；同节闸门要求“托盘 / 通知缺口 → 原生胶水或明确降级 ADR”。
- 迁移计划 §7.1 行为映射表（第 418 行）同时把桌面端通知点击回调列为已知缺口并要求“Phase 2 验证”：系统通知（隐藏提示、库存点击打开 URL、车辆告警点击回主窗口）→ `tauri-plugin-notification` 发送；点击回调用原生 `UNUserNotificationCenter` delegate 或语义降级；差距 / 动作：“桌面端点击回调是已知缺口，Phase 2 验证”。
- `notes/desktop-spec.md` §8 F1 行定义：
  - 能力：通知点击回调——隐藏到托盘提示（**无**点击回调）、库存告警（点击打开 URL 后主窗口）、车辆告警（点击回主窗口）；`Notification.isSupported()` 守卫。
  - 验收：Click handlers fire；URLs opened only http/https；hidden info has no click handler；unsupported platform skips；**if native click callback is unavailable, ADR documents degradation**。
- `notes/desktop-spec.md` §9.4 冻结了通知语义：所有通知先检查 `Notification.isSupported()`；隐藏到托盘提示 `窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。` 无点击处理；库存告警标题 `item.name + (" 有货" | " 库存更新")`、正文 `item.label` 或 `item.goodsName + " 现在有货了"` / `"监控的商品现在有货了"`，点击时若 `item.url`（仅 http/https）则 `shell.openExternal` 后 `showMainWindow()`；车辆告警标题 `alert.title`、正文 `alert.body`，点击 `showMainWindow()`；告警规则（默认低电 20、胎压 2.2–3.4 bar、胎温 75 °C、冷却 6 h、env 覆盖、`vehicle-alerts.json`）与 webhook（飞书 / 企微 / 钉钉 / 通用）同节。
- 迁移计划 §11 风险登记第 5 项（第 561 行）：Tauri 托盘 / 通知 / 窗口细节与 Electron 不一致（中，体验回归；Phase 2 POC；原生胶水；规格测试；可接受降级需 ADR）。§13 D12 是自动更新 / 公证，与通知点击无关。
- Phase 2 POC 现状（`poc/tauri-poc/`，round 3）：
  - `src/` 中没有任何 Notification / `UNUserNotificationCenter` / `Notification.isSupported()` 代码或测试模式；`Cargo.toml` 未引入 `tauri-plugin-notification`（离线 registry 中亦无该插件），POC 无 Info.plist / `.app` bundle。
  - 证据中不存在通知点击/发送的执行结果；F1 当前状态为 **FAIL**（`DEFERRED:` + 显式残余缺口：未实现、未验证）。本 ADR 即该 Phase 2 降级决策草案（Status: Proposed，待批准）；在批准并完成实现/验证前，F1 保持 FAIL/DEFERRED。
  - 托盘（`TrayIcon`、面板、`Show/Hide Panel`）与主窗口（`create_main_window` / `showMainWindow` 等价入口）已在 POC 中可用，但仅 3 项菜单，无面板动作与 `nio:tray:refresh`；F1 的通知点击路径没有任何可复用的已实现行为。

## Decision（决策草案：采用“语义降级”，不阻塞 Phase 2）

**建议（待批准）**：在 Phase 2 不实现原生通知点击回调（`UNUserNotificationCenter` delegate / 通知点击事件），对通知语义采用**显式降级**——即发出**无点击回调的通知**，并把“点击后的目标动作”改为用户可从托盘/主窗口手动触发的等价路径：

1. **发送与能力守卫**：若 Phase 5 引入 `tauri-plugin-notification`（或通过 `objc2` 直接调用 `UNUserNotificationCenter`），每条通知发送前必须执行 `Notification.isSupported()` 等价检查；不支持时**跳过发送**并记录原因（不 panic、不阻塞主流程）。Phase 2 POC 不新增该依赖；本 ADR 仅记录目标语义。
2. **隐藏到托盘提示**：保持与 Electron 相同的标题/正文（desktop-spec §9.4 冻结文案），**无点击处理**（Electron 本身即无 click handler）；点击菜单栏托盘图标可重新打开主窗口/面板。此项无降级差异。
3. **库存告警（降级）**：通知标题/正文保持冻结文案（`item.name + " 有货"/" 库存更新"`，`item.goodsName` 等规则不变），但**不注册点击回调**；点击通知不会自动打开 `item.url` 或主窗口。降级后的替代路径：点击菜单栏托盘图标 / 主窗口打开主窗口，在应用内查看库存监控条目；`item.url` 的外部打开仅在应用内由用户显式触发，并且只允许 `http:`/`https:`（禁止 `file:`、自定义 scheme、`javascript:` 等）。不得在通知正文/标题中嵌入 token、cookie 或完整 URL 查询串。
4. **车辆告警（降级）**：标题 `alert.title`、正文 `alert.body` 保持冻结文案；**不注册点击回调**；点击通知不会自动聚焦主窗口。替代路径：用户点击菜单栏托盘图标（左键 toggle 面板 / 右键 `Show Panel`）或 Dock 图标激活主窗口查看告警；告警规则、冷却、状态文件 `vehicle-alerts.json` 与 webhook 逻辑不受影响（仍按 §9.4 实现于核心，通知仅作展示）。
5. **外部 URL 安全**：若未来实现点击回调，只允许 `http:`/`https:` 且必须是有效 URL；不打开 `file:`/`javascript:`/`data:` 或其他 scheme，不把原始 payload 直接当 URL。本降级方案不自动打开任何 URL。
6. **验收口径（降级路径）**：F1 只有在以下条件全部满足后才可改为 PASS（或经批准后标记为“已接受降级”）：(a) `Notification.isSupported()` 守卫有执行证据（支持与不支持两条路径）；(b) 三类通知的标题/正文与 §9.4 冻结语义逐项比对；(c) 明确记录“无点击回调”的降级行为与残留用户体验差异；(d) 外部 URL 仅 http/https 的检查（若实现点击回调）；(e) 由用户/评审在本 ADR 上批准（Status → Accepted 或明确接受降级）。**本 ADR 保持 Proposed 时，F1 仍为 FAIL/DEFERRED。**

**明确不选择的方案（Phase 2）**：

- **方案 A：Phase 2 实现并验证原生 `UNUserNotificationCenter` delegate 点击回调。** 未选择原因：需要 `.app` bundle / Info.plist / 通知权限与签名（D4 FAIL、无 Developer ID）；POC 无 `tauri-plugin-notification`（离线 registry 不可用）且无真实通知发送/点击验收环境；点击回调在 AppKit 中需要 Objective-C delegate、`UNUserNotificationCenterDelegate` 与主线程桥接，且“隐藏到托盘提示无点击处理 / 库存告警打开 URL 后主窗口 / 车辆告警回主窗口”三种行为需要真实通知中心交互测试（无法自动化验证点击）。在 D4 打包与签名未完成前，引入该原生胶水会把未验证面叠加到 Phase 2。
- **方案 B：保留 Electron 通知 helper。** 未选择原因：与迁移目标冲突，且任何 Electron helper 都需要单独发布/签名/协调；通知是 Phase 5 桌面等价项，不是 D1 登录决策阻塞项。
- **方案 C：不发送任何通知。** 未选择原因：会丢失库存/车辆告警的可见性；语义降级仍保留通知展示，仅去掉点击后的自动动作。

## Consequences（影响）

- **正面**：Phase 2 不被通知点击回调阻塞；F1 的降级有明确、可审计的 ADR 记录（满足 desktop-spec §8 F1 的“if native click callback is unavailable, ADR documents degradation”条款与迁移计划 §5 的“明确降级 ADR”）；不引入未签名/未验证的通知插件或原生 delegate 代码，不扩大 ACL、capability 或网络出口。
- **负面 / 残留风险**：库存告警点击不会自动打开 `item.url` 或主窗口；车辆告警点击不会自动聚焦主窗口；用户需通过托盘/主窗口手动查看。对重度依赖通知点击跳转的用户，这是可感知的体验降级，必须在 Phase 5 发布说明中写明；Phase 5 若决定实现原生点击回调，需新增/更新 ADR（或把本 ADR 改为“已实现、无降级”），并补齐真实通知中心交互验证与 `.app` 签名/权限（D4）。
- **安全**：降级方案不自动打开外部 URL；若未来实现点击回调，必须保持 http/https-only 与 URL 校验；通知内容不得包含 token/cookie/完整敏感查询串。
- **状态**：F1 保持 **FAIL + DEFERRED**（`evidence/results.json`、`REPORT.md` §4/§7.1）。本 ADR 转为 Accepted（接受降级或采用原生实现）时，需同步更新 `evidence/results.json` F1 行、`REPORT.md`、`notes/desktop-spec.md`（仅在批准后调整状态说明，验收条件不变）与迁移计划 §7.1/§11 风险 5 的风险记录；不得在未批准时把 F1 改为 PASS。

## Open gate（转 Accepted 前必须完成）

1. **批准**：由用户/评审明确接受“无点击回调”的降级语义（或改为实现原生 delegate），并在本 ADR 上记录决定与日期。
2. **实现位置确认**：Phase 5 确定通知发送由 `nio-notify` / 核心进程（webhook 与告警规则）与 Tauri 壳（系统通知展示）之间的边界；确认 `tauri-plugin-notification` 或 `objc2` `UNUserNotificationCenter` 路径与签名要求（D4）。
3. **`Notification.isSupported()` 守卫证据**：支持与不支持（或无权限）两条路径的执行记录；不支持时跳过且不阻塞。
4. **冻结文案比对**：隐藏到托盘提示、库存告警、车辆告警的标题/正文与 desktop-spec §9.4 逐项核对。
5. **URL 安全**：若实现点击回调，http/https-only 校验与失败路径测试；若维持降级，记录“不自动打开 URL”。
6. **真实通知交互验证（若实现原生点击回调）**：在签名 `.app` 中对三类通知执行点击观察并记录（遵循证据脱敏规则）。

## Evidence（当前证据与缺口）

- `poc/tauri-poc/evidence/results.json` F1 行：FAIL — `DEFERRED:`，并引用本 ADR（Proposed）。
- `poc/tauri-poc/REPORT.md` §0/§4 F1/§7.1 第 16 项/§8.2 第 8 项：显式记录 F1 与计划 §7.1 的冲突与残余缺口。
- `poc/tauri-poc/notes/desktop-spec.md` §8 F1、§9.4（冻结通知语义）。
- `docs/rust-tauri-migration-plan.md` §5 Phase 2 项 8/闸门、§7.1 第 418 行、§11 风险 5 第 561 行。
- 缺口：`src/` 无 Notification / `UNUserNotificationCenter` / `Notification.isSupported()` 代码与测试；`Cargo.toml` 无通知插件；无 `.app` bundle（D4 FAIL）；无点击回调/通知交互执行证据；本 ADR 未批准。

## Related（关联）

- [ADR 0008：D1 桌面登录架构](0008-d1-desktop-login.md)
- [ADR 0011：D4 macOS 发布打包、签名与公证](0011-d4-macos-release-packaging.md)（`.app` / Info.plist / 签名 / 公证是通知权限与点击回调的前提）
- `poc/tauri-poc/notes/desktop-spec.md`（§8 F1、§9.4 通知与告警）
- `poc/tauri-poc/REPORT.md`、`poc/tauri-poc/evidence/results.json`
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§5 Phase 2 闸门、§7.1 第 418 行、§11 风险 5 第 561 行）
