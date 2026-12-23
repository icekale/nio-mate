# NIO Mate 方案 C 迁移计划（React + Rust + Tauri）

> 状态：**实施级迁移计划**（Phase 0 已收口；Phase 1 契约产物已产出 `4291f72`，待评审确认）
> 日期：2026-12-24（Phase 1 契约冻结更新）
> 配套文档：`docs/architecture-roadmap.md`（决策与阶段总览）、`docs/teslamate-alignment.md`（功能对齐方案）
> 适用决策：方案 C —— 保留 React 前端，后端由 TypeScript/Node 改为 Rust，桌面壳由 Electron 换成 Tauri，继续保留 SQLite 与 Docker 部署形态。
> 基线快照：`main @ 4291f72`（阶段 1 `040b461`、阶段 2 `44b97a2`、Phase 0 收口 `7c3dbf0`、Phase 1 契约冻结 `4291f72`）。最新盘点：**15 张表**（阶段 2 新增 `energy_sessions` / `energy_samples` / `geofences`，收口新增 `energy_backfill_state`）、**54 个非测试脚本 / 13,902 行**、**34 个测试文件 / 221 个用例**、`app-server` 30 处路由匹配。契约产物见 `docs/contracts/README.md` 与 `docs/adr/`；后续阶段的行号以 `4291f72` 为准。
> 审阅：2026-12-24 已按事实 / 技术 / 一致性三路审阅意见修订；Phase 0 收口后同步基线。

---

## 0. 一页摘要

- **路线不变**：React（`src/`）、Docker 网页版（`apps/web/`）、SQLite 与既有数据目录是迁移中的稳定面；重写的是 `scripts/` 后端、`electron/` 桌面壳，以及 `apps/session/` 中除浏览器登录 worker 之外的服务端部分。
- **前置条件**：Phase 0 功能收尾 → 契约冻结与黄金样例 / 影子比对工具 → 才允许写 Rust 生产代码。
- **两个验证闸门**：
  1. **登录闸门（Phase 2）**：macOS WKWebView 能否捕获 `nio-account-info`、完成短信 / 人机验证 / 同盾 Black-Box、持久化并静默续期。不通过则桌面与 Docker 都保留 Node + Playwright/Chromium 登录 sidecar。
  2. **影子比对闸门（Phase 3/4）**：同一输入下 Rust 与 TS 的落库结果、API 响应、保留策略逐项一致，才允许切换写路径与生产流量。
- **推荐架构**：一个 Rust workspace 同时服务 Docker 与桌面；桌面用 Tauri v2 监督 `nio-mated` 子进程；React 源码零改动，通过同源本地 HTTP 访问 Rust API，由 Tauri initialization script 同步注入 `window.nioAccount` / `window.nioTray` 兼容 shim；浏览器登录抽象为 `BrowserLoginProvider`，Docker 必选 sidecar，桌面视 Phase 2 结果决定。
- **粗略工期**：单人全职、不扩张范围的前提下约 3.5–6 个月（包含测试与验收）；Phase 2 原型可与 Phase 0 / Phase 1 并行。详见 §12。

| 阶段 | 内容 | 出口闸门 |
|---|---|---|
| Phase 0 | TS 完成 TeslaMate 对齐（含阶段 2 补能会话） | 功能稳定、测试全绿、契约可冻结 |
| Phase 1 | 契约冻结 + 黄金样例 + 影子比对基线 | 契约评审通过、版本化策略生效 |
| Phase 2 | Tauri 验证性原型（登录 / 托盘 / origin） | PASS/FAIL 报告与 ADR，确定是否保留登录 sidecar |
| Phase 3 | Rust 领域核心（只读影子模式） | 与 TS 输出逐项一致 |
| Phase 4 | Rust 接管 Docker 后端（采集 / API / 会话 / 通知） | 契约测试、长时间运行、升级 / 回滚通过 |
| Phase 5 | Electron → Tauri 桌面迁移 | 桌面功能对等、签名与数据迁移通过 |
| Phase 6 | 清理 TS 核心与旧部署形态，处理侧功能 | 旧栈退役、文档与 CI 收口 |

---

## 1. 目标、范围与原则

### 1.1 目标

1. 后端（采集、调度、会话、SQLite、HTTP API、通知、MQTT）改为 Rust 实现，支持单二进制分发与低资源常驻。
2. 桌面壳由 Electron 换成 Tauri v2，React 前端与用户界面保持不变，安装体积和常驻内存下降。
3. Docker 部署继续保留，且由同一套 Rust 核心服务支撑；默认 SQLite + 轻量拓扑，Postgres / Grafana / Mosquitto 保持可选、默认关闭。
4. 现有用户数据、配置、会话加密格式、JSON 快照、SQLite 数据库、API 形状与端口约定尽量不破坏；升级不需重新配置（登录 Cookie 可能需重登，见 §7.4）。
5. 许可证保持 AGPL-3.0-or-later，保留原有 NOTICE 与 MIT 声明；复用 TeslaMate 资产时按 `NOTICE` 要求标注修改。

### 1.2 非目标

- 不重写 React UI，不切换到 Leptos / Dioxus 等 Rust 前端框架。
- 不重写 `apps/web/` 的 vanilla 页面与 `src/modules.tsx` 共享界面。
- 不重写为 Elixir / Phoenix，不复制 TeslaMate 品牌或默认开启其重型依赖。
- 不做 1Hz 实时曲线，不伪造高频数据；NIO 接口仍是签名 URL + 轮询，受服务端限流约束。
- 不在 Phase 0 完成前启动 Rust / Tauri 生产代码重写。
- 不承诺"纯 Rust、零 Node"：浏览器登录 / 同盾黑盒在可预见阶段仍可能需要 Chromium / Playwright sidecar。

### 1.3 六条实施原则

1. **先冻结，后重写**：没有写进契约与黄金样例的行为，不进入 Rust 实现。
2. **TS 是 oracle**：切换前，现有 111 个 `node:test` 用例、真实脱敏样例和影子比对结果就是规格。
3. **单一写者**：同一数据目录同一时间只允许一个进程写 JSON / SQLite；TS 与 Rust 不得同时写生产库（影子模式只读或写独立影子库）。
4. **按能力分层**：纯领域计算 → 存储 → NIO 客户端与会话 → HTTP API / 通知 → 桌面壳，逐层切换，每层可独立回滚。
5. **浏览器能力显式化**：官网登录、续期、同盾 Black-Box、网易验证码统一走 `BrowserLoginProvider` 契约，不散落在业务代码里。
6. **可回滚**：每次切换保留旧二进制 / 旧 TS 服务与迁移前备份；数据库变更只做向后兼容的增量迁移。

---

## 2. 现状基线

### 2.1 代码规模与层次

| 层 | 位置 | 规模（约） | 现状职责 | 迁移处理 |
|---|---|---|---|---|
| 后端脚本 | `scripts/` | 54 个非测试 `.ts` / 13,902 行（含契约/影子工具）；全仓 34 个测试文件 / 8,361 行 / 221 个用例 | 采集、认证会话、NIO 客户端、SQLite、HTTP API、通知、补能会话、侧功能、调度、契约守卫、影子比对 | 核心改 Rust；侧功能后迁或 sidecar；测试作为 oracle |
| React 前端 | `src/` | 非测试 `.ts/.tsx` 13,725 行（测试 112 行；合计约 13.8k 行） | 桌面看板 / 托盘面板 / 共享 Workspace | 保留；仅 Tauri 桥与拖拽标记微调 |
| Electron 壳 | `electron/` | 7 个 `.ts`，约 1,322 行 | 窗口、托盘、面板、账号登录、通知、打包入口 | 换 Tauri |
| Docker 会话 / 网页 | `apps/` | `apps/session` 975 行；`apps/web` 4,250 行（JS/CSS/HTML） | `apps/session`（登录、鉴权、代理、noVNC）+ `apps/web` 静态页（含 `modules/` 补能 / 行程 / 状态 / 更新 / 围栏 / 设置页） | 服务端逻辑改 Rust；`browser.ts` worker 保留为 sidecar；`apps/web` 不动 |
| 部署与文档 | `deploy/`、`docs/`、`.github/` | — | Compose、nginx、Unraid / QNAP、CI | 收敛部署形态；CI 增 Rust / macOS 任务 |
| 测试 | `*.test.ts` | 34 文件 / 221 个 `test()` | 纯函数、mock HTTP、临时 SQLite、签名向量、API 路由、网页模块、契约漂移守卫、影子变异校验 | 全部保留为 TS 对照基线，新增 Rust 与影子测试 |

### 2.2 运行拓扑与端口

| 形态 | 进程 / 入口 | 监听 | 说明 |
|---|---|---|---|
| 桌面（Electron） | `electron/main.ts` + `app-server.ts` | `127.0.0.1:17659`（占用则随机端口） | 同源提供 `dist` 静态页与 `/api/*`、`/data/*`；主窗口 / 托盘面板 / 登录窗口 |
| Docker（当前） | `apps/session/server.ts` | 容器 `0.0.0.0:17861`，Compose 默认只发布到宿主机 `127.0.0.1` | 账号状态机、登录 worker（fork `browser.ts`）、`/api/session`、`/screen` WebSocket → x11vnc；其余 `/api/*`、`/data/*` 经 `Workspace` 转给同进程 `createAppServices`；同时直接提供 `apps/web` |
| Docker（legacy） | `fetch-all.ts --serve` + nginx | fetcher 无宿主机发布端口（容器内默认绑定 `127.0.0.1:8787`，需 `NIO_FETCH_HOST=0.0.0.0` 才能被 nginx 以 `nio-fetcher:8787` 访问）；nginx 宿主机 `${WEB_PORT:-8088}` | 手动 Token 模式；`Dockerfile.fetcher` 缺 `COPY src`、nginx 代理缺多个新路由、fetcher 无鉴权。**不作为等价基线，计划收敛或退役** |
| 开发 | Vite dev server | `5173` | 代理 `/api/*` 到 `127.0.0.1:8787`（本地 dev 目标）；部分新路由未列代理 |
| 登录 sidecar 内部 | Xvfb / x11vnc / Chromium | Xvfb `:99`，x11vnc `127.0.0.1:5900` | 仅通过 `/screen` WebSocket 暴露 |

关键事实：全仓 **无 SSE / EventSource**，前端全部靠 `fetch` 轮询（TaskPanel 4s、日志 3s、TrayPanel 30s、Workspace 60s 等）；唯一的 WebSocket 是 Docker 登录画面 `/screen`。

### 2.3 数据、认证与外部依赖

- **SQLite**：`<base>/nio-mate.db`（首次自动复制旧 `nio-dash.db` 及 `-wal` / `-shm`），WAL + `synchronous=NORMAL`，使用 Node 22 内置 `node:sqlite`。当前共 **15 张表**：
  - 镜像 / 统计：`checkin_records`、`orders`、`vehicle_snapshots`、`vehicle_daily`、`notifications`；
  - 车辆日志（阶段 1，`040b461`）：`positions`、`drives`、`vehicle_states`、`software_updates`、`car_settings`、`global_settings`；
  - 补能会话（阶段 2，`44b97a2`）：`energy_sessions`（`kind: charge | swap`）、`energy_samples`、`geofences`；
  - 回填标记（Phase 0 收口，`7c3dbf0`）：`energy_backfill_state`（per-scope positions/orders 指纹，零会话 scope 不重复全量扫描）。
  - 无 `PRAGMA user_version` 或迁移表；全部 `CREATE TABLE IF NOT EXISTS`（新增表可静默升级已有库）。`positions` 尚无保留策略；`recordVehicleLog` 每次采样全量重建派生表。
  - **作用域不统一**：文件目录 fallback 用 `account`，SQLite / API 用 `default`，无登录 profile 用 `local`；`notifications` 无 profile / vehicle 列。
- **JSON 快照**：`vehicle.json`、`history.json`、`last-fetch.json`、`change*.json`、`checkin*.json`、`welfare.json`、`journey*.json`、`daily*.json`、`power.json`、`fetch-log.json`、`auth-slots.json`、`stock-watch.json`、`vehicle-alerts.json`、`card-layout.json`、`window-state.json` 等。读路径仍以 JSON 为主，SQLite 承担历史与派生统计。
- **目录**：Electron `userData = ~/Library/Application Support/nio-mate/`，`data/`、`profiles/<profile>/<vehicleId|account>/`、`config.env`、`nio-session.enc`、`session.key`、`login-device.json`。Docker 为 `/data`、`/keys`（Compose 卷 `session-data` / `session-keys`）。
- **认证**：没有 refresh token。所谓续期是带已有 Cookie / storageState 让浏览器再次加载 `https://www.nio.cn/`，等待官网 JS 轮换或延长 `nio-account-info` Cookie；失败退避、`reauth` 需重新登录。
  - 桌面：两个持久化隔离分区 `persist:nio-plus-account` / `persist:nio-plus-alternate` + `cookies.on('changed')` 捕获；另有原生短信 / 密码网关（RSA-OAEP 混合哈希 + SHA3-256 pepper）与网易验证码、同盾 Black-Box。
  - Docker：Node fork 一次性 worker，Playwright + Chromium（`/usr/bin/chromium`）+ Xvfb + x11vnc + noVNC（`/screen`）；账号存 `/data/session.enc` + `/keys/session.key`。
  - **两套加密格式**：桌面是 JSON envelope `{v:2,alg:'aes-256-gcm',iv,tag,data}` + base64 key；Docker 是二进制 `iv(12)|tag(16)|ciphertext` + 原始 32 字节 key。都是 AES-256-GCM、无 AAD。
- **外部接口**：NIO 登录网关（`gateway-front-external.nio.com/moat/...`）、车辆发现 / 车况 / widget（`app.nio.com`、`icar.nio.com`，MD5 签名与多种 widget 签名模式）、换电 / 服务订单（cursor / params / raw）、签到 / 福利 / 盲盒 / 活动、同盾 `palm.nio.com/static/fm.js`、网易验证码 `cstaticdun.126.net`、高德逆地理 `restapi.amap.com`、库存 `vtravel.link2shops.com`、Webhook（飞书 / 企微 / 钉钉 / 通用 JSON）。
- **配置**：约 100 个 `NIO_*` 标识（含约 21 个兼容别名、动态前缀 `NIO_VEHICLE_<X>` / `NIO_CHANGE_<X>`），`/api/config` 按 vehicle / change / general / map 四段返回，敏感值用 `'••••••••'` 遮罩。兼容别名约 21 个：`NIO_API_URL/MODE/METHOD/BODY/HEADERS/SIGN/TIMESTAMP`、`NIO_ACCESS_TOKEN/AUTHORIZATION/COOKIE/USER_AGENT/SIGN_ALGO/SIGN_SECRET/DEVICE_ID/ID`，以及动态读取前缀 `NIO_REGION/APP_ID/LANG/APP_VER/WIDGET_FUNCTIONS/WIDGET_SIZE`。注意 `env-file.ts` 四段数组只覆盖约 45 个键，大量 `NIO_*` 实际由 `process.env` 直接读取（如 `NIO_ALERT_LOW_SOC` / `NIO_ALERT_COOLDOWN_MIN`、`NIO_STOCK_WATCH_*`、`NIO_CHROMIUM_PATH`、`NIO_MYSTERY_BOX_PAGE_URL`、`NIO_CHECKIN_USER_AGENT`，以及 `NIO_APP_MODE` / `NIO_DATA_DIR` / `NIO_ENV_FILE` / `NIO_PROJECT_ROOT` / `NIO_USER_DATA` / `NIO_FETCH_HOST` / `NIO_FETCH_PORT` / `NIO_DASH_PORT` / `NIO_DASH_SECCOMP` / `NIO_WEB_PASSWORD` / `NIO_SKIP_LEGACY_MIGRATION` 等运行 / 部署变量）；冻结时必须扫描全部 `process.env.NIO_*` 读取点、动态前缀与 `deploy/.env.example`。

### 2.4 阶段 0 收口状态

- **阶段 2 已合入 `main`（`44b97a2`）**：统一补能会话（`kind: charge | swap`）、充电明细采样、地理围栏、电价 / 服务费、费用计算、Docker 网页端补能 / 行程 / 围栏页面。落盘表为 `energy_sessions` / `energy_samples` / `geofences`；路由为 `/api/energy-summary`、`/api/energy-sessions`、`/api/energy-sessions/:id`、`/api/energy-sessions/:id/cost`、`/api/geofences`、`/api/geofences/:id`、`/api/drives/:id`；Docker 网页端新增 `apps/web/modules/`（`modules.js` + `core.js` + `modules.css` + 测试）。早期 TeslaMate 风格表名 `charging_processes` / `charges` / `addresses` 未采用，D9 按落盘实现裁决。
- **Phase 0 收口（`7c3dbf0`）**：修复复审遗留的 7 项低优先级问题——零会话 scope 回填标记（新增 `energy_backfill_state` 表）、换电订单单条异常隔离（SAVEPOINT + 字段收窄）、网页端错误路径清理与表单恢复、legacy 链接经父窗口导航、充电入库集成测试、换电围栏 / 采样测试、网页模块自动化测试；并补 app-server 路由快照测试与签名黄金向量。当前 167 个用例全绿。
- **已裁决（D9，以落盘实现为准）**：`vehicle_states` 语义为 driving / charging / parked / swap（非 TeslaMate 的 online / asleep / offline）；`positions` 保留现有字段（含 `charge_state`、`charging_power_w`，暂不补速度 / 海拔 / 电压 / 电流 / 相数 / 充入电量）；`drives` 切分阈值（80m、0.08km、2h）在 Phase 1 契约中冻结；新表全部 `CREATE TABLE IF NOT EXISTS`，`PRAGMA user_version = 1` 与保留策略在 Phase 1 落地；作用域规范化（`local` / `default` / `account`）在 Phase 1 契约中给出 canonical key 与兼容读取方案。
- 阶段 3（未实现，按 D8 处理）：MQTT + Home Assistant discovery、Grafana 预置 dashboard、导入导出 / GPX、PWA、多语言、只读 API token、邮件 / Telegram 通知等。D8 建议：Postgres / Grafana / Mosquitto 继续可选、默认关闭；MQTT 按“新设计契约（无 TS oracle）”冻结并附完整 payload / HA discovery fixtures（见 §4.7、§13）。

### 2.5 测试基线

- 命令：`npm run typecheck`、`npm test`（`node --import tsx --test scripts/*.test.ts src/lib/*.test.ts apps/session/*.test.ts`）、`npm run build`、`node --check apps/web/modules/modules.js apps/web/modules/core.js`。
- 基线 `4291f72`：34 个测试文件 / 221 个用例（阶段 1 `040b461` 23 / 111 → 阶段 2 `44b97a2` 24 / 129 → Phase 0 收口 `7c3dbf0` 27 / 167 → Phase 1 契约冻结 `4291f72` 34 / 221）。覆盖：会话与加密、车况 / 订单 / 签到 / 福利 / 盲盒、告警、SQLite 及保留策略、配置脱敏、请求体上限、窗口 bounds、托盘聚合、补能会话 / 换电 / 围栏与费用、充电入库（7 天窗口与降级）、签名黄金向量、app-server 路由快照、网页模块路由 / API / 渲染冒烟，以及 SQLite DDL 对照、OpenAPI 路由漂移、env 扫描覆盖、作用域、会话向量、通知 payload、影子变异校验。
- 剩余缺口：无 React / Electron / Tauri e2e；无 `apps/session` 的 typecheck 与真实 Chromium 测试；CI 仅在 Ubuntu Node 22 跑 typecheck / test / build；部分侧功能（福利 / 盲盒 / 库存等）仍无全路由覆盖。

---

## 3. 目标架构

### 3.1 拓扑

```
┌──────────────────────────── 桌面（macOS）────────────────────────────┐
│  Tauri v2 壳（Rust）                                                │
│   ├─ 主窗口 / 托盘 / 托盘面板 / 菜单 / 通知 / 单实例 / 窗口状态      │
│   ├─ window.nioAccount / window.nioTray 兼容 shim（IPC → Tauri commands）│
│   ├─ 监督子进程 nio-mated（本地 HTTP，同源提供 dist + /api + /data）    │
│   └─ BrowserLoginProvider：WKWebView 独立 data store 或 Chromium sidecar │
└──────────────────────────────────────────────────────────────────────┘

┌──────────────────────────── Docker / NAS ────────────────────────────┐
│  nio-mate（Rust，单二进制）                                          │
│   ├─ 采集 / 调度（tokio） + NIO 客户端 + 会话状态机 + 加密存储         │
│   ├─ SQLite（rusqlite）+ JSON 快照                                    │
│   ├─ axum：/api/*、/data/*、/api/session、/screen WebSocket、静态页面  │
│   ├─ MQTT（可选，rumqttc） + Webhook / 告警                           │
│   └─ BrowserLoginProvider → Node/Playwright/Chromium/Xvfb/x11vnc/noVNC sidecar │
│  可选 profile：Postgres / Grafana / Mosquitto（默认关闭）             │
└──────────────────────────────────────────────────────────────────────┘
```

### 3.2 Rust workspace 划分

建议 Cargo workspace 放在仓库根（`crates/` + `src-tauri/`），随代码演进逐步落地：

| Crate | 职责 | 关键内容 | 依赖（建议） |
|---|---|---|---|
| `nio-core` | 纯领域计算，无 IO | 作用域键、`localDayKey` / TZ 日界、trips / states / updates、充电 / 换电会话切分、围栏匹配、电价 / 费用、电池健康、统计、保留策略决策 | `chrono`/`jiff`、`geo`、`serde`；`proptest` 仅 dev |
| `nio-store` | SQLite + 文件存储 | schema 版本迁移、各表 repository、JSON 快照原子写、保留 / 清理任务、备份包 | `rusqlite`（bundled）或 `sqlx`、`serde_json`、`fs2` / 文件锁、`tempfile` |
| `nio-auth` | 账号与会话 | `NioSession` 状态机、双 envelope 编解码、密钥管理、原生登录协议、`BrowserLoginProvider` trait 与 sidecar 适配、`dash_auth` / `dash_view` | `aes-gcm`、`sha2`、`sha3`、`md-5`、`base64`、`rand`、`rsa`（混合 OAEP 需自研或保留 sidecar）、`hmac`、`subtle` |
| `nio-fetch` | NIO 客户端与调度 | 车况 / widget / 附加接口、换电订单、签到 / 福利 / 股票等；请求头、签名、白名单、错误分类；车辆 / 换电 / 签到 / 福利调度与单飞锁 | `reqwest`（rustls）、`tokio`、`tokio-util`、`serde_json`、`url` |
| `nio-api` | HTTP / WS 服务 | 兼容 app-server 与 session 路由、静态资源、SPA fallback、鉴权 / Host-Origin / CSRF、请求体上限、`/screen` WebSocket 代理、SSE 缺口保持轮询语义 | `axum`、`tower-http`、`tokio-tungstenite`、`mime_guess`、`bytes` |
| `nio-notify` | 通知与告警 | Webhook（飞书 / 企微 / 钉钉 / 通用）、车辆告警、MQTT 发布与 HA discovery（后续） | `reqwest`、`rumqttc` |
| `nio-mated` | 可执行文件 | 子命令：`serve`、`fetch`、`migrate`、`doctor`、`backup`；Docker 与桌面共用 | `clap`、`tracing`、`tracing-subscriber` |
| `src-tauri` | Tauri v2 桌面 | 主窗口、托盘、面板、登录 WebView、菜单、通知、单实例、自启、窗口状态、IPC 命令、sidecar 管理、数据迁移、签名配置 | `tauri`、`tauri-plugin-*`、`objc2`（必要时） |
| `apps/session`（保留） | 浏览器 sidecar | 现有 `browser.ts` 的 Playwright/Chromium/Xvfb/x11vnc/noVNC worker 边界 | Node + `playwright-core`，薄协议 |

> 侧功能（福利 / 盲盒 / 签到 / 股票 / 活动 / Radio / 车辆照片 / 快速配置）先不新建 crate，Phase 6 再决定迁移、sidecar 或退役。

- **依赖方向（避免循环）**：`nio-core`（纯函数，注入 clock / TZ）← `nio-client`（`reqwest` + 签名 + 错误分类 + 系统 / 自定义 CA 根）← `nio-auth`（`NioSession`、envelope、`BrowserLoginProvider`）← `nio-fetch`（调度与采集）← `nio-api` / `nio-notify` ← `nio-mated`；`src-tauri` 只通过 `nio-mated` 读取快照 / 窗口状态并监督子进程，`nio-auth` 不得反向依赖 `nio-fetch`。
- **数据目录单一所有者**：`nio-mated`（桌面与 Docker 共用）独占 `data/`、`config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json` 的读写；`src-tauri` 不直接写数据目录（或把 UI 偏好拆到独立目录），避免与核心争抢写者。
- **TLS 根证书**：`reqwest` + rustls 需加载系统信任库，并兼容 `NODE_EXTRA_CA_CERTS` / `SSL_CERT_FILE` 环境变量，保持与 Node 部署一致。
- **时钟 / 时区注入**：`nio-core` 的 `localDayKey` 等接收注入的 `Tz` 与 clock，不直接读系统时钟 / 时区。

### 3.3 进程、端口与同源策略

- **进程模型（桌面）**：不内嵌服务库，改为监督子进程 `nio-mated`（推荐：与 Docker 复用同一可执行文件、崩溃自动重启、退出可控）。启动顺序：单实例锁 → 数据迁移 → 绑定 `127.0.0.1:17659`（原子 bind，占用则回退随机端口）→ 等待 `/health` → 创建隐藏登录 WebView → 创建主窗口；退出先关窗口再终止子进程。
- **桌面 origin**：Tauri 主窗口加载 `http://127.0.0.1:<port>/` 以保持与当前 Electron 相同的同源环境（相对 `fetch`、Cookie、CSP、canvas `getImageData`）。注意 Tauri v2 中这是 remote origin：必须在 capability 中为**主窗口 label**显式列出 `remote.urls`（精确 origin），并配置精确 origin 导航 guard；避免 `http://127.0.0.1:*` 通配。优先固定 17659 避免端口变化导致 capability 失效；若远程页面无法安全使用 IPC，则桌面壳不依赖 IPC 驱动页面，或只保留经鉴权的本地桥。**登录 `www.nio.cn` 的 WebView 与子 frame 不授予任何 capability / IPC**。Phase 2 对比“本地 HTTP 同源”与“Tauri 自定义协议 + CORS / IPC”，默认前者。
- **Docker**：Rust `nio-mate serve` 监听 `17861`（容器内 `0.0.0.0`，宿主机沿用当前发布方式），接管 `apps/session/server.ts` 与 `app-server.ts` 的职责；`browser.ts` 保留为同容器内子进程，放在独立进程组，按 worker 分配 display / 端口或清理 `:99` 锁，cancel / 超时 / 退出时整组 kill；`/screen` 保持原始 TCP splice（保留 `Sec-WebSocket-Protocol: binary`、`dash_view` owner 与 phase 校验）；`browser.ts` 依赖的 `parseWebLogin` 需抽成 sidecar 自有模块。`apps/web` 与 `dist` 由 Rust 直接提供或继续由 nginx 提供（二选一，Phase 1 冻结）。
- **legacy `deploy/`**：`fetcher + nginx` 拓扑作为过渡存在，计划在 Phase 4 由 `nio-mate` 镜像替代或直接标记退役（D7 在 Phase 1 出口前裁决）；QNAP 脚本中的 `nio-dashboard` / `nio-fetcher` 约定一并清理。
- **端口 / 路径保留**：`17659`、`17861`、`/data`、`/keys`、`session-data`、`session-keys`、`NIO_DASH_PORT`、`NIO_FETCH_PORT`、`WEB_PORT` 在过渡期不变。

### 3.4 浏览器能力边界（`BrowserLoginProvider`）

统一抽象，输入 `{mode: "login" | "renew", priorState?, timeoutMs}`，输出 `{ok, login: {token, expiresAt, userId}, state?, errorKind}`：

| 运行环境 | 实现 | 说明 |
|---|---|---|
| Docker / NAS | 现有 Node + Playwright + Chromium + Xvfb + x11vnc + noVNC worker | **必须保留**（Linux 无 WKWebView）；Rust 管状态机、加密存储、验证、调度、`/screen` 代理 |
| 桌面（Phase 2 PASS） | Tauri 独立 WKWebView / `WKWebsiteDataStore` | 按账号固定两个独立 data store（对应 Electron 的 `persist:nio-plus-account` / `persist:nio-plus-alternate`）；macOS 公开 API `WKWebsiteDataStore(forIdentifier:)` 仅 macOS 14+，需确认 Tauri/wry 版本是否暴露 `data_store_identifier` 及支持的最低系统版本；HttpOnly Cookie 通过 `with_webview` + objc2 `WKHTTPCookieStore.getAllCookies` / observer 读取（页面 JS 读不到）；WKWebView 无 `flushStore`，需测立即退出后的持久化；升级时尝试把 `SavedLogin.token` 注入 `WKHTTPCookieStore` 以免重登 |
| 桌面（Phase 2 FAIL） | Chromium sidecar（可见窗口登录、隐藏 / 无头续期） | Tauri 无 Node 运行时：需同时打包 Node（或 Rust 重写 CDP 自动化）、`playwright-core` 与 Chromium `.app`（数百 MB，嵌套 helper 需单独签名 / 公证，`externalBin` 仅支持单可执行文件）；Electron 的隐藏窗口续期与 Black-Box 依赖 headed 隐藏窗口，`--headless=new` 可能被同盾检测。Phase 2 必须并行验证该回退方案（体积 / RSS / 签名布局 / headed-offscreen 或被服务端接受），设 PASS/FAIL 预算 |

- sidecar 协议：不要沿用 `process.send`；改为长度分帧 stdio 或仅本机 `0600` Unix socket；每次访问独立进程、硬超时、取消清理父进程退出；启动时移除 `NIO_WEB_PASSWORD` 等无关环境变量；Cookie 只经 IPC 传递，不落盘、不进 argv / env。sidecar 与 `scripts/nio-session.ts` 共享的 `parseWebLogin` 等类型抽成 sidecar 自有模块，避免 Phase 6 移除 `scripts/` 时断链。
- 同盾 Black-Box 与网易验证码依赖真实浏览器执行第三方脚本：优先 sidecar 提供；WKWebView 仅作为 Phase 2 的待验证项，不提前假设可行。注意 WKWebView 为 WebKit 引擎，而现有登录 / Black-Box 使用 Chrome 131 UA；仅覆盖 UA 不提供 Chromium fingerprint / UA-CH 行为，同盾 / 网易可能拒绝，Phase 2 必须做服务端接受度测试。
- 原生短信 / 密码登录协议：SHA3-256 + 首字符 pepper（`scripts/nio-login.ts:71` 按 **UTF-8** 编码；文档早期误写作 UTF-16）、非标准 OAEP（label 为 SHA3-256，MGF1 为 SHA-256）、BigInt。Rust `rsa` crate 不直接支持混合哈希，**先保留 Node 小 helper 或用固定向量验证自定义实现**，不要阻塞核心迁移。

### 3.5 数据所有权与并发

- 一个数据目录只允许一个写者。Docker 单进程 `nio-mate`；桌面为监督子进程 `nio-mated`（Tauri 壳不直接写数据目录，或仅写独立 UI 偏好目录）。禁止 Electron / Docker / CLI 同时写同一目录。
- Rust 存储采用**单写者**模型（专用写线程 / 队列）+ WAL + 显式事务；读走连接池或共享只读连接。`vehicle-log` 的全量重建改为批量 / 增量重算（行为需与 TS 一致）。
- JSON 与 SQLite 双写：明确权威源（JSON 为最新快照读取源，SQLite 为历史 / 派生），沿用当前语义但补事务边界与失败回滚；影子模式只读生产库或写独立影子库。
- 新增 `PRAGMA user_version` 与迁移清单；禁止再依赖 `CREATE TABLE IF NOT EXISTS` 给旧库补列。

### 3.6 技术选型清单

| 领域 | 建议 | 备注 |
|---|---|---|
| 运行时 | `tokio` | 调度、HTTP、sidecar 管理 |
| HTTP 服务 | `axum` + `tower-http` | 兼容路由、静态、CORS / CSP / 请求体限制 |
| HTTP 客户端 | `reqwest` + `rustls` | 避免 OpenSSL / musl 交叉编译问题；禁用重定向按现状配置 |
| JSON | `serde` / `serde_json` | NIO 动态响应先用 `Value` + 宽松解析，避免过早严格 struct |
| SQLite | `rusqlite`（bundled）优先 | 同步 API、内置 SQLite、行为与 `node:sqlite` 最接近；单写者线程；备选 `sqlx`（离线编译检查） |
| 时间 | `chrono`（或 `jiff`） | 必须复刻 `localDayKey` 的本地时区日界与 DST 行为 |
| 加密 | `aes-gcm`、`sha2`、`sha3`、`md-5`、`rsa`、`hmac`、`subtle`、`base64` | 用现有 TS 输出做向量；混合 OAEP 需验证 |
| 签名 / 工具 | `url`、`uuid`、`rand` | URLSearchParams 排序 / 编码与重复字段必须逐字节一致 |
| 地理 | `geo` | 围栏、距离、geohash；保持 haversine 口径一致 |
| MQTT | `rumqttc` | 外部 broker 优先，默认关闭；HA discovery |
| 日志 | `tracing` + `tracing-subscriber` | 字段白名单脱敏，禁止输出 Cookie / token / 原始响应敏感段 |
| CLI | `clap` | `serve` / `fetch` / `migrate` / `doctor` |
| 桌面 | Tauri v2 + 官方插件 | `tray-icon`、`notification`、`single-instance`、`autostart`、`opener`、`window-state`（或自研 clamp）、`shell`（sidecar）；`window-vibrancy` 视平台效果 |
| 原生胶水 | `objc2` / `objc2-app-kit` / `objc2-web-kit` | 仅当 Phase 2 需要自定义 `WKWebsiteDataStore` / 托盘面板层级 / 交通灯位置时引入 |
| 前端构建 | 保持 Vite 双入口（`index.html` + `tray.html`） | 继续保留 `apps/web/modules` 的 esbuild 产物流程 |
| 测试 | Rust 内置测试 + `insta` + `proptest`；TS `node:test` 作 oracle | 影子比对独立工具 / CI job |

---

## 4. Phase 1 契约冻结清单

> 冻结产物建议落在 `docs/contracts/`：Markdown 说明 + JSON Schema / DDL / fixtures；任何后续变更带版本与兼容策略。

### 4.1 SQLite

- 导出 15 张基线表（`7c3dbf0`：阶段 2 的 14 张 + 收口新增 `energy_backfill_state`）的现有 DDL（列顺序、类型、NOT NULL、PK、UNIQUE、索引），加入 `PRAGMA user_version = 1` 与迁移清单：空库、现有 v0 `nio-mate.db`、旧 `nio-dash.db` 三个起点；v0→v1 必须是**幂等的建表 / 校验 + 版本戳**（老版本可能未跑过当前 DDL），并冻结连接 pragma（`foreign_keys`、`busy_timeout`、`journal_mode`、`synchronous`）与“旧 TS 读新库”的增量列兼容。
- 冻结仍缺的规则：`positions` 保留策略（参照 `vehicle_snapshots` 7 / 90 天与日聚合）、`rebuildDerived` 的增量 / 批量语义、WAL / checkpoint 策略、`notifications` 的 profile / vehicle 归属、**作用域规范化**（禁止 `local` / `default` / `account` 混用：定义 canonical key，列出现有文件目录用 `account`、SQLite/API 用 `default`、无登录用 `local` 的每类产物来源，提供兼容读取或一次性回填迁移，脱敏真实库干跑，并加含 `local`/`default`/`account` 行与文件的升级测试）。
- 已落盘，Phase 1 写入契约并冻结：`energy_sessions`（`kind: charge | swap`、`source` / `cost_source` / `confidence` / `order_no` 语义）、`energy_samples`、`geofences`、`energy_backfill_state` 的字段 / 索引 / 切分阈值 / 费用公式；D9 已裁决不保留 `charging_processes` / `charges` / `addresses` 这些早期 TeslaMate 风格命名，以阶段 2 落盘实现为准。
- 裁决阶段 1 语义偏差：`vehicle_states` vs `states`、`software_updates` vs `updates`、driving/charging/parked/swap vs online/asleep/offline、`positions` 是否补速度 / 海拔 / 充电明细字段（已含 `charge_state` / `charging_power_w`）。
- 冻结保留策略测试（把 `analytics-retention.test.ts`、`vehicle-log.test.ts` 的断言升级为黄金样例）。

### 4.2 HTTP API

- 三套入口逐条对照并选定**基准**（建议：`app-server.ts` + `apps/session/server.ts` 为基准；legacy `fetch-all.ts` / nginx 的 D7 在 Phase 1 出口前裁决——收敛到单服务或标记退役）。必须给出三入口路由表，逐组标明 **Rust 冻结 / sidecar 代理 / 退役**。
  - `app-server`（桌面 / 内部）：`/health`、`/api/fetch-log` 与别名 `/fetch-log`、`/api/storage-files`、`/api/checkin-history`、`/api/tray`、`/api/analytics`、`/api/drives`、`/api/drives/:id`、`/api/vehicle-states`、`/api/software-updates`、`/api/car-settings`、`/api/global-settings`、`/api/energy-summary`、`/api/energy-sessions`、`/api/energy-sessions/:id`、`/api/energy-sessions/:id/cost`、`/api/geofences`、`/api/geofences/:id`、`/api/welfare*`、`/api/backup`、`/api/auth-slots`、`/api/quick-auth`、`/api/stock-watch`（GET）、`/api/stock-watch/check`（POST）、`/api/stock-watch/auth`（PUT）、`/api/stock-watch/poll-sec`（PUT）、`/api/stock-watch/ack-alert`（POST）、`/api/vehicle-photos`（GET）与 `/api/vehicle-photos/<angle>`（GET / PUT）、`/api/geocode/reverse`、`/data/*`、`/api/card-layout`、`/api/config*`、`/config*`、`/trigger*`、`/api/fetch-*`、静态资源与 SPA fallback。
  - `apps/session`：`/health`、`/api/session`、`/api/{login,renew,verify,select,cancel,logout}`、`/auth/login`、`/screen` WebSocket、`/data/*` 与 `/api/*` 的白名单 / `X-Vehicle` / `X-Dash` / `dash_auth` / `dash_view` / `phase` 约束。
  - 冻结：方法、别名、状态码、错误 JSON（`ok` / `error` / `result` / `imported`）、`Cache-Control` / `CORP` / CSP、请求体上限（20MB backup、12MB photo、1MB quick-auth、512KB stock、256KB config、64KB settings / layout）、Host / Origin / `sec-fetch-site` 校验、无 SSE 决策。
- 侧功能去留（D3）必须在 Phase 1 出口前裁决：哪些路由族由 Rust 实现、哪些经 sidecar 代理、哪些退役；`nio-fetch` 的 Phase 4 范围与 §6 优先级需与此一致（若某侧功能在 Phase 4 后仍需从 Docker 网页访问，写明 sidecar / 代理路径）。
- 明确桌面 / Docker 的多车寻址与只读 API token 是否纳入（当前 `/api/drives` 等隐式取 activeSession 或 `default`）。
- 输出 OpenAPI / 路由契约表与一组路由级快照测试；app-server 路由测试已覆盖 stock-watch、vehicle-photos、`/fetch-log` 别名、补能 / 围栏与空库快照（`7c3dbf0`），Phase 1 在此基础上冻结。

### 4.3 环境变量与配置

- **以扫描为准**生成变量清单 / JSON Schema：扫描全部 `process.env.NIO_*` 读取点、`readVehicleEnv` / `readChangeEnv` 动态前缀、`env-file.ts` 四分区、`poll-interval.ts` 默认值与 `deploy/.env.example` / `src/lib/env-config.ts`（不能只以 `env-file.ts` 为准，它仅覆盖约 45 个键）。清单含名称、分区、默认值、上下限、布尔约定（仅 `'1'`）、兼容别名（约 21 个）、动态前缀、加载优先级（app-server `override:true` vs fetch-all 进程 env 优先）。
- 冻结遮罩占位值 `'••••••••'` 与敏感键规则；轮询下限 15 秒、行驶 / 白天 / 夜间 / FOTA 默认值、换电回退 `NIO_POLL_INTERVAL`；告警阈值与冷却；`NIO_TRAY_DISPLAY`；`NIO_APP_MODE` 分支语义（`electron` / `docker` / 未设置）。
- 明确 `deploy/.env.example`、`apps/session` 卷内 `config.env`、Electron `config.env` 三种位置的一致加载策略。

### 4.4 文件、目录与备份

- 逐文件冻结：路径函数、作用域（base / account / vehicle）、JSON 形状、最大条数 / 大小、原子写规则（建议补 `fsync` 与目录 `fsync`）。
- 冻结 `paths.ts` 的目录布局与 `profiles/<profile>/<vehicleId|account>` 规则；统一 `card-layout.json`、`stock-watch.json` 等隐式文件归属。
- 备份包：`format: 'nio-mate-backup', version: 1`，当前 18 个 JSON 白名单、20MB 上限；决定是否纳入 SQLite / session / stock-watch / alerts / auth-slots / photos。
- `public/data` 同步子集、`/data/*` 白名单、车辆照片存储与格式。

### 4.5 会话与加密

- 两套 envelope 各生成固定密钥 / 固定 IV 的加解密测试向量：
  - Electron：JSON v2 envelope + base64 32 字节 `session.key`；
  - Docker：raw `iv|tag|ciphertext` + raw 32 字节 `/keys/session.key`。
- 冻结 `SavedLogin`、`SavedAccount`（含 Playwright `storageState`）、`login-device.json`、`profile = sha256(userId)[:24]`、`vehicleKey = sha256(profile + ':' + vehicleId)[:24]`、`dash_auth` HMAC、`dash_view`。
- 明确 key 缺失 / 损坏时的行为矩阵：无 key 且无密文 → 生成；有密文但 key 缺失 / 损坏 / 长度不对 → **报错，不得静默重建覆盖**（注意：当前桌面 `scripts/local-crypto.ts#loadOrCreateLocalKey` 会静默生成新 key 并覆盖，本规则相对 TS 是有意的行为变更；需先对齐 TS 或在黄金样例中记录该差异，并说明已有 Electron 安装遇到该情形时的体验与恢复路径）；base64 / hex 解码的宽松规则一并冻结。目录 `0700`、文件 `0600`（当前 Electron 未设置 `0700`，属新增要求）、写临时文件 + fsync + rename。数据 / key 迁移必须在任何核心进程加载 key 之前完成。
- 冻结 Cookie 解析：`nio-account-info` 域名 / 名称、`access_token` / `accessToken` / `token`、JWT `exp` 覆盖、秒 / 毫秒、Cookie 过期取 min；桌面与 Docker 续期语义差异。

### 4.6 桌面 IPC 与窗口行为

- 冻结 `window.nioAccount`（`onCommand`、`onDataUpdated`、`status`、`login`、`refresh`、`vehicles`、`select`、`logout`、`sendLoginCode`、`nativeLogin`）与 `window.nioTray`（`close`、`open`、`refresh`、`checkin`、`welfare`、`selectCar`、`quit`、`resize`、`onRefresh`）形状、事件名（`nio:command`、`nio:data-updated`、`nio:tray:refresh`）与错误文本约定。
- 冻结主窗口（1180×790、最小 960×640、`hiddenInset` / 交通灯 / sidebar vibrancy / 透明、关闭隐藏到托盘、单实例、Dock 激活）、托盘面板（342×470、无边框、透明、`alwaysOnTop`、`visibleOnAllWorkspaces` + full screen、失焦隐藏、350ms 防抖、定位 6px gap / 8px 边距、高度 clamp、`resize` IPC）、菜单快捷键（`CmdOrCtrl+,`、`CmdOrCtrl+Alt+S`、`CmdOrCtrl+R`、`CmdOrCtrl+1..7`、缩放、全屏）、列表项启动、通知点击行为、`window-state.json` 与多屏 clamp。
- 前端入口 `src/main.tsx:7-8` 在 React 启动前同步读取 `window.nioAccount`：冻结为“Tauri initialization script 同步注入 shim（不修改 React 源码）”；如确需源码改动，必须列为经批准的例外并附回归测试。

### 4.7 外部接口、签名与 MQTT

- 固定签名向量：`signedVehicleGet`（重复字段、排序、URLSearchParams 编码、常量、Bearer）、widget 三种签名模式（`md5_append` / `md5_prepend` / `md5_append_key`）、`gatewayRoutes` 白名单、错误分类（`NioAuthError` / `NioSignError` / `VehicleAccessError`）。
- 脱敏保存登录 4 接口、`switch/cars`、RVS status、widget/info、`getTabOrder`（cursor / params / raw）、签到、福利、盲盒、活动、高德逆地理、库存商品的请求 - 响应样例。
- MQTT 契约：若 MQTT 不进入 Phase 0（无 TS 实现 / oracle），则按**新设计契约**冻结：完整 payload schema、主题 `nio_mate/cars/$car_id/*`、retain、HA discovery JSON fixtures、broker / 鉴权策略（默认不启动 broker）与版本化规则，并在 D8 与 Phase 1 出口记录“无 TS oracle”的决定；否则先在 Phase 0 补最小 TS 发布器作为 oracle。
- 冻结通知 payload（飞书 / 企微 / 钉钉 / 通用）与告警规则（低电、未锁、充电完成、胎压 / 胎温）。
- `fetch-log-detail.ts` 的日志详情 payload 形状与 32,000 字符 body 截断规则纳入契约 fixtures。

### 4.8 冻结产物与版本策略

- `docs/contracts/sqlite.md` + DDL / 迁移脚本；`http-api.md` + OpenAPI；`env.md` + Schema；`files.md`；`session-format.md` + fixtures；`external-apis.md`；`desktop-ipc.md`；`mqtt.md`。
- `fixtures/`：脱敏真实响应、数据库快照、签名 / 加密向量、预期的 API 响应与派生结果。
- **影子比对语料 `fixtures/shadow/`**：场景 manifest（固定 TZ / now / 输入；脱敏真实快照 + 合成边界用例）、来源与脱敏规则、确定性排序 / ID 规范化规则、浮点 / 时间 / 取整容差、预期输出 schema；比对工具需通过**变异校验**（注入已知差异时必须失败），不能只靠“TS 对 TS 自检”。
- 版本策略：schema `user_version`、API 路径保持向后兼容、MQTT topic 版本化（如需变更）；任何冻结后的契约变更需 ADR 与影子测试更新。

---

## 5. 分阶段实施计划

### Phase 0 — 功能收尾（TypeScript，进行中）

- **目标**：完成 TeslaMate 对齐阶段 2（充电 + 换电统一补能会话、电量明细、围栏 / 电价 / 费用、Docker 网页端）以及 D8 确认的少量阶段 3 项（例如 MQTT 最小 TS 发布器，若选择在 Phase 0 提供 oracle）；保证测试全绿、接口稳定。
- **工作**：阶段 2 实现与验收；补齐缺失测试（app-server 路由、签名、补能 / 围栏、多车 / 多账号）；整理文档语义偏差；冻结前重新提交一次干净基线。
- **出口**：`typecheck` / `test` / `build` 通过；阶段 2 已合入 `main`；行为有测试固定；工作树干净。
- **说明**：本阶段不开始 Rust / Tauri 生产实现；Phase 2 原型可在独立 POC 目录 / 分支提前进行，不触碰主工作树。Phase 0 工期与功能进度相关，若 slip 会直接推迟关键路径（见 §11 / §12）。

### Phase 1 — 契约冻结与比对基线（约 1–2 周）

- **目标**：把 §4 全部落成文档、schema 与 fixtures，建立影子比对工具和版本策略。
- **工作**：
  - 导出并评审契约文档与测试向量；
  - 写影子比对工具：固定 `TZ` / `now` / 数据副本，运行 TS 与 Rust（或后续 Rust 输出），规范化排序后 diff SQLite 表、API JSON、JSON 文件；
  - 把现有测试断言升级为黄金样例；
  - 统一作用域 / 时区 / 迁移 / 保留策略规则，并裁决 D3 / D7 / D9；在 TS 侧补确定性 clock / TZ 注入（或文档化 Node preload）与 volatile 字段清单；影子比对快照用 SQLite online backup 或停写者 + JSON 同点复制；
  - 备份 / 回滚流程落地。
- **出口**：契约评审通过（含 D3 / D7 裁决）；黄金样例可重复；比对工具通过变异校验（注入已知差异必须失败）；契约版本生效。
- **产出**：`docs/contracts/*`、`fixtures/`、`scripts/shadow-compare`（或等价工具）、ADR。

### Phase 2 — Tauri 验证性原型（决策关键项约 1–2 周；完整 8 组验证约 2–3 周，可与 Phase 0/1 并行）

- **目标**：用独立最小 Tauri v2 POC 验证高风险平台能力，产出 PASS / FAIL 矩阵与登录方案 ADR。优先做**决策关键组**（登录 / Cookie / Black-Box、托盘面板、origin），通知 / 迁移演练等可后置到 Phase 5，或相应上调工期。
- **验证项**：
  1. 独立 WKWebView data store 捕获 `nio-account-info`（含 HttpOnly 枚举、value / domain / path / expires / secure / httpOnly / sameSite），能复用 `parseWebLogin` 语义；记录目标最低 macOS、Tauri/wry 版本的 `data_store_identifier` API、固定 store UUID、cookie 观察方式与持久化时机；测试 JS cookie、HttpOnly cookie、清空单库、立即退出、两账号轮换；
  2. 官网登录页所需脚本 / iframe / XHR / 第三方域（`www.nio.cn`、`app.nio.com`、`gateway-front-external.nio.com`、`palm.nio.com`、`cstaticdun.126.net` 等）；注意 WKWebView 为 WebKit，UA 覆盖不等于 Chromium fingerprint / UA-CH，需做 Black-Box / 验证码的服务端接受度测试；
  3. 短信 / 密码 / 网易验证码交互，同盾 `fm.js` Black-Box 在 WKWebView 中生成并被服务端接受；
  4. 持久分区 / 两个账号轮换 / 清空单分区 / 重启持久化 / 跨日静默续期 / 账号切换事务 / `SavedLogin.token` 注入 `WKHTTPCookieStore` 免重登测试；
  5. **并行的 Chromium sidecar 回退验证**：打包体积 / RSS、Node + Playwright + Chromium 签名与公证布局、隐藏 headed / offscreen / `--headless=new` 续期与 Black-Box 服务端接受度，给出明确 PASS/FAIL 与预算；
  6. 托盘与托盘面板：定位、`pop-up-menu` 层级、全屏工作区、失焦隐藏、350ms 防抖、透明 / 毛玻璃；
  7. origin 策略：`http://127.0.0.1:<port>` 同源 + 主窗口 label capability `remote.urls` + 精确 origin 导航 guard vs `tauri://` 自定义协议；CSP、相对 fetch、canvas、Leaflet、dnd-kit；验证端口回退与登录 WebView 无 IPC；
  8. 通知点击回调、窗口状态、菜单快捷键、单实例、自启、外部链接白名单、Electron `userData` → Tauri 数据目录一次性迁移演练（可后置，见 Phase 5）。
- **闸门**：登录 / 续期 / Black-Box 任一 FAIL → 桌面采用 Chromium sidecar（若 sidecar 打包 / 签名预算也不通过，则重新评估保留 Electron 作为登录 helper）；托盘 / 通知缺口 → 原生胶水或明确降级 ADR；origin 方案确定。
- **出口**：POC 报告 + 决策 ADR（登录、sidecar 预算、origin、打包 / 签名 / 平台）。

### Phase 3 — Rust 领域核心（影子模式，约 3–5 周）

- **目标**：建立 `crates/` workspace 与 `nio-core` / `nio-store`，在不写生产库的前提下与 TS 输出比对。
- **工作**：
  - 实现作用域 / 路径 / 时间（`localDayKey`、TZ、DST）、`stateOfPosition`、`buildDrives`、`buildStates`、`buildSoftwareUpdates`、haversine、保留策略等纯函数；
  - 覆盖阶段 2 的充电 / 换电会话、围栏 / 电价 / 费用计算；
  - `nio-store`：rusqlite 连接、`user_version` 迁移、schema / repository、只读影子库写入与比对导出；
  - 影子比对：同一份 `positions` / `orders` / `checkin` 输入，TS 与 Rust 输出的表行与 JSON 逐项对比（ts / id / 状态 / 整数精确，浮点按 Phase 1 容差）；
  - 属性测试与边界：空数据、单点、时区跨越、DST、非法 GPS、缺失字段、重复采样、阈值边界、多车 / 多账号、历史大数据量；
  - 性能基线：全量重建 vs 增量 / 批量重算；保留策略在大历史库上的耗时。
- **出口**：黄金样例 + 生产脱敏快照比对通过；无生产写路径；`cargo test` / clippy 通过；比对报告入库。

### Phase 4 — Rust 接管 Docker 后端（约 5–8 周）

- **目标**：Rust 取代 Docker 路径上的 Node 服务端（会话服务 + app-server + fetcher），浏览器登录保留 sidecar。
- **工作**：
  - `nio-auth`：双 envelope 兼容编解码、key 管理矩阵、`NioSession` 状态机、续期 / 退避 / `reauth`、原生登录协议（或 sidecar）、`dash_auth` / `dash_view`、`/api/session` 路由；
  - `nio-fetch`：NIO 车辆 / widget / 附加接口 / 换电订单 / 阶段 2 所需客户端；请求头 / 签名 / 白名单 / 错误分类；轮询调度、单飞锁、重启恢复；告警与 Webhook；P2 侧功能按 D3 裁决走 sidecar / 代理或后置；
  - `nio-api`：app-server 全路由 + session 路由 + `/data/*` + 静态资源 + `/screen` WebSocket 原始 TCP splice（保留 binary 子协议、owner / phase 校验）+ 请求体限制 + Host / Origin / CSRF 校验；
  - sidecar 进程管理：同容器子进程、独立进程组、按 worker 分配 display / 端口或清理 `:99` 锁，cancel / 超时 / 退出整组 kill；`browser.ts` 依赖的 `parseWebLogin` 等抽为 sidecar 自有模块；read-only / seccomp / 384m tmpfs 下做孤儿进程与重登 soak；
  - `nio-store` 接生产写路径，JSON 快照与 SQLite 原子写；
  - Docker 镜像改为 Rust 二进制 + 保留登录 sidecar（Node / Chromium）与现有卷 `/data`、`/keys`；legacy `fetcher + nginx` 按 D7 处理（替换或退役）；
  - MQTT（若已冻结）与可选 Compose profile；
  - 双跑 / 金丝雀：先用影子输出与只读验证，再通过配置开关切换流量；保留 TS 服务作回滚。
- **出口**：API 契约测试全过；登录 / 续期 / 切换 / 2FA / reauth 集成测试；72 小时稳定性与内存测试；多账号 / 多车升级隔离测试；Docker 升级 / 回滚演练（使用真实旧数据）；Web 网页端功能对等；若 MQTT 在本阶段交付，HA discovery 订阅与主题 payload 验收通过。
- **风险控制**：切换前自动备份；数据库迁移可逆或至少旧版本可读；sidecar 失败可明确报错并回退。

### Phase 5 — Electron → Tauri（约 5–8 周）

- **目标**：桌面壳切换为 Tauri，React UI 不变，功能与体验对等。
- **工作**：
  - Tauri 应用骨架、主窗口、托盘、托盘面板、菜单 / 快捷键、单实例、自启、隐藏到托盘、窗口状态、通知、外部链接、DevTools / 日志；
  - 监督 `nio-mated` 子进程并保持本地同源；通过 initialization script 同步注入 `window.nioAccount` / `window.nioTray` shim，**React 源码零改动**（如确需改动按 §7.2 例外流程）；
  - 登录 provider（按 Phase 2 决策：WKWebView 或 Chromium sidecar）；Black-Box / 验证码 / 原生登录；
  - 数据目录迁移：`nio-dash-plus` → `nio-mate` 既有逻辑 + Electron `nio-mate` → Tauri 新目录，按 §7.4 暂存式迁移事务与双目录状态标记执行；会话 / 配置 / 窗口状态 / data / profiles 全量兼容；
  - 打包与发布：productName、icon、category、identifier、稳定签名（ad-hoc designated requirement 或 Developer ID + 公证）、自动更新决策；
  - 保留 Electron 构建一个发布周期作回滚；两套用户数据路径不能同时写（跨应用启动保护 / 状态标记）。
- **出口**：桌面验收清单（§9.5）；干净安装 + 从 Electron 升级测试 + 降级回滚测试；多屏 / 托盘 / 全屏 / 睡眠唤醒 / 登录续期 / 通知点击；签名验证通过；内存与体积达到 Phase 5 基线目标。

### Phase 6 — 收口（约 1–2 周）

- 移除 Electron 与旧 `scripts/` 核心；决定侧功能（福利 / 盲盒 / 签到 / 股票 / 活动 / 照片 / 快速配置）迁移、sidecar 或退役；清理 legacy `deploy/`、`build-electron.mjs`、`sign-mac.mjs`；更新 README、部署脚本、CI、NOTICE / 文档；清除临时兼容开关。

---

## 6. 模块迁移映射

优先级：**P0** = Phase 3/4 核心；**P1** = Phase 4 依赖 / 阶段 2 相关 / 桌面必需；**P2** = Phase 6 或 sidecar / 退役。

| 模块（`scripts/`） | 现状职责 | 迁移目标 | 优先级 / 备注 |
|---|---|---|---|
| `analytics-store.ts` (397) | SQLite 建表、写入、保留、查询、旧库复制 | `nio-store` | P0；先补版本与迁移 |
| `vehicle-log.ts` (430) | positions / drives / states / updates / settings 派生 | `nio-core` + `nio-store` | P0；增量重算、与 TS 逐行对齐 |
| `paths.ts` (90)、`atomic-write.ts` (14) | 目录 / 文件路径、原子写 | `nio-store` | P0；统一作用域与 fsync |
| `nio-session.ts` (191)、`local-crypto.ts` (73) | 会话状态机、HTML 解析 / 加密 | `nio-auth` | P0；两套 envelope 兼容 |
| `nio-desktop-api.ts` (159)、`nio-api.ts` (136)、`nio-widget.ts` (155)、`nio-rvs.ts` | 车辆发现、签名、车况 / widget、错误分类 | `nio-fetch` | P0；签名 golden 向量 |
| `nio-login.ts` (359)、`mystery-box-blackbox.ts` (242) | 短信 / 密码登录、同盾黑盒 | `nio-auth` + 浏览器 sidecar | P0/P1；混合 OAEP 与黑盒先走 sidecar |
| `fetch-vehicle.ts` (197)、`vehicle-extra.ts` (201)、`fetch-server.ts` (218)、`poll-interval.ts` (139)、`fetch-log.ts` (295) | 车况拉取、补充接口、调度、日志 | `nio-fetch` + `nio-store` / `nio-api` | P0；轮询与重启恢复 |
| `auth-slots.ts` (86)、`http-headers.ts` (44)、`http-body.ts` (52) | 请求头 / 请求体 / 认证槽位 | `nio-fetch` / `nio-api` | P0 |
| `env-file.ts` (181)、`env-config-api.ts` (109)、`quick-auth.ts` (273) | 配置读写、遮罩、快速导入 | `nio-store` / `nio-api` | P0（配置）/ P2（quick-auth） |
| `app-server.ts` (669)、`storage-files.ts` (114)、`card-layout-api.ts` (67)、`amap-geocode.ts` (33) | HTTP API、静态、备份、布局、逆地理 | `nio-api` / `nio-store` | P0；全路由契约测试 |
| `vehicle-alerts.ts` (260)、`notify.ts` (47)、`tray-panel.ts` (152) | 告警、Webhook、托盘聚合 | `nio-notify` / `nio-api` | P1；托盘状态保留 `/api/tray` |
| `fetch-change.ts` (383)、`nio-change.ts` (221)、`power-home.ts` (171) | 换电 / 服务订单、家充 HAR | `nio-fetch` / `nio-core` | P0/P1；阶段 2 补能会话依赖，需优先 |
| `fetch-all.ts` (131) | CLI --watch / --serve 旧入口 | `nio-mated` | P1；旧部署收敛后退役 |
| `fetch-checkin.ts` (208)、`checkin-schedule.ts` (141)、`nio-checkin.ts` (132) | 签到与调度 | `nio-fetch` | P2；可先 sidecar |
| `fetch-welfare.ts` (557)、`nio-welfare.ts` (833)、`nio-mystery-box.ts` (463)、`nio-radio.ts` (187)、`nio-activity.ts` (160) | 福利 / 盲盒 / Radio / 活动 | `nio-fetch` 或 sidecar | P2；先评估退役 / 保留 |
| `stock-watch.ts` (691)、`stock-watch-api.ts` (137) | 库存监控与 API | `nio-fetch` / `nio-api` | P2；桌面通知点击回调需单独实现 |
| `vehicle-photos.ts` (148) | 车辆照片上传 / 读取 | `nio-api` | P2 |
| `fetch-log-detail.ts` (215) | API 请求 / 响应日志详情构建，32,000 字符截断 | `nio-store` / `nio-api` 日志详情 | P0；payload 形状与截断规则纳入 fixtures |
| 工具类（`postman-to-env.ts`、`sync-public-data.ts`、`cli-main.ts`） | 导入 / 同步 / 入口辅助 | `nio-mated` 或退役 | P2 |
| `build-electron.mjs`、`sign-mac.mjs` | Electron 打包 / 签名 | Tauri 构建链替换 | P2；随 Electron 退役 |

> 注：表中行数为 `040b461` 基线；阶段 2（`44b97a2`）新增 `scripts/energy-log.ts`（及其测试）并改动 `analytics-store.ts`、`app-server.ts`、`fetch-vehicle.ts`、`fetch-change.ts`；Phase 0 收口（`7c3dbf0`）新增 `apps/web/modules/core.js` 与 `scripts/{app-server,nio-signing,web-modules}.test.ts`。`energy-log.ts`、`analytics-store.ts`、`app-server.ts`、`fetch-vehicle.ts`、`fetch-change.ts` 仍按 P0/P1 迁移，`apps/web/modules/*` 保留不动。

| 模块（`electron/`） | 迁移去向 | 优先级 |
|---|---|---|
| `main.ts`（窗口、菜单、单实例、通知、窗口状态、本地服务启动） | `src-tauri` + 自研窗口状态 / 托盘逻辑 | P1 |
| `tray.ts`、`status.ts`、`tray-panel.ts` | `src-tauri`（`tray-icon` + 独立面板窗口 + IPC 校验） | P1 |
| `nio-account.ts`（官网登录分区、原生登录、账号 IPC） | `nio-auth` + Tauri 登录窗口 / sidecar | P1 |
| `preload.ts`、`tray-preload.ts` | Tauri initialization script / command shim 或最小改造入口 | P1 |

---

## 7. 桌面迁移（Electron → Tauri）专项

### 7.1 行为映射与差距

| 现状（Electron） | Tauri v2 方案 | 差距 / 动作 |
|---|---|---|
| `BrowserWindow` 主窗口、`hiddenInset`、`trafficLightPosition`、`vibrancy:'sidebar'`、透明 | 主窗口 config + `title_bar_style(Overlay)` / `hidden_title` + `window-vibrancy`（需 `macOSPrivateApi`）；交通灯位置用原生胶水或验证版本支持 | Phase 2 POC；`-webkit-app-region` 由 initialization script 注入样式或 Tauri 配置兼容，不改 React CSS 源文件 |
| 关闭隐藏到托盘、单实例、Dock 激活、退出 | `CloseRequested` prevent + hide；`tauri-plugin-single-instance`；`RunEvent::Reopen` / `ExitRequested` | 保留首次隐藏通知行为 |
| 应用菜单与快捷键（页面切换、刷新、缩放、全屏、登录项） | `tauri::menu` + `on_menu_event`；`tauri-plugin-autostart` + `CheckMenuItem` | 复合 `role` 菜单需手拼；验证 accelerator |
| 托盘图标（template）、标题、tooltip、菜单、左键 / 右键 | `TrayIconBuilder` + `icon_as_template` + `set_title` / `set_menu` + `TrayIconEvent` | 30 秒刷新；macOS 左键面板 / 右键菜单；`rect` 坐标换算验证 |
| 托盘面板 342×470、无边框透明、`pop-up-menu`、全工作区全屏、失焦隐藏、350ms 防抖、定位、`resize` | 独立窗口 + `Focused(false)` + `Monitor.work_area` 自研定位 + 状态机；必要时 `objc2` 设 `NSWindowLevel` / full-screen auxiliary | 复用 `src/lib/window-state.test.ts`、`scripts/tray-panel.test.ts` 规格；保留 `nio:tray` 行为 |
| 系统通知（隐藏提示、库存点击打开 URL、车辆告警点击回主窗口） | `tauri-plugin-notification` 发送；点击回调用原生 `UNUserNotificationCenter` delegate 或语义降级 | 桌面端点击回调是已知缺口，Phase 2 验证 |
| `window-state.json` 多屏 80×40 重叠校验与 clamp | 自研保存 / 恢复（或插件 + 恢复前 clamp） | 复用 `src/lib/window-state.ts`；迁移旧文件 |
| 外部链接、DevTools、日志、渲染器崩溃重建 | `tauri-plugin-opener`（限 http/https）；debug 打开 DevTools；console / load 监听；原生进程终止恢复 | Electron 的 `render-process-gone` 无直接等价，需评估 |
| GPU 禁用与 Chromium switches（macOS 26 + Electron 35） | WKWebView 无对应物，删除并在目标 macOS 版本重测 | 属 Electron 特定 workaround |
| 登录窗口：`session.fromPartition`、`cookies.on('changed')`、权限 / 下载拦截、`clearStorageData`、`seedSiteCookie` | 独立 WKWebView data store、`WKHTTPCookieStore` 枚举 / observer、导航 guard、清空；或 Chromium sidecar | **最大风险**；按 Phase 2 闸门决策 |

### 7.2 IPC / preload 兼容

- 目标：保持 `window.nioAccount`、`window.nioTray` 与 `AccountStatus` / `NioCodeResult` / `TrayBridge` 形状不变，**React 源码零改动（`src/` 与 `apps/web/` 不产生 diff）**。
- `src/main.tsx:7-8` 在模块顶层同步判断 `window.nioAccount`：
  - 主方案：Tauri initialization script 在页面脚本执行前同步注入 shim（内部调用 `invoke`，事件用 `listen` 转成回调）；只注入主窗口顶层 frame，不注入登录 WebView / 第三方 frame；
  - 备选（仅在主方案不可行时）：改造入口改为显式平台判断 / 等待桥就绪——须作为经批准的例外并附回归测试。
- 通道映射：
  - `nio:account` → Tauri commands（`account_status` / `account_login` / `account_refresh` / `account_vehicles` / `account_select` / `account_logout` / `account_send_code` / `account_native_login`）；
  - `nio:tray` → panel 命令；`nio:command` / `nio:data-updated` / `nio:tray:refresh` → `emit` / `listen`；
  - Electron 的 sender 校验（主窗口 origin、panel mainFrame）改为 window label + capability + 必要 origin 校验；登录 `nio.cn` WebView 不注册任何业务 command。
- 拖拽区：Electron 使用的 `-webkit-app-region` 通过 initialization script 注入样式或 Tauri 窗口配置实现 `data-tauri-drag-region`，不改 `src/desktop.css`；`NioAccountPanel.tsx:112-115` 的错误文本清洗在 shim 中做映射，不改 React 源文件。
- 验收：`git diff <冻结基线> -- src/ apps/web/` 为空（除经批准的极小 allowlist，且每项附回归测试）。

### 7.3 登录与 Cookie 闸门

- 冻结验证矩阵（Phase 2 POC 逐项记录 PASS / FAIL，含目标最低 macOS 版本）：
  1. 独立 data store 加载 `https://www.nio.cn/`，枚举 HttpOnly Cookie 并解析 `nio-account-info`；重启后可读；刷新后能区分 rotated / extended / unchanged；记录 `WKWebsiteDataStore(forIdentifier:)` 最低 macOS 版本与 Tauri/wry API；
  2. 短信 / 密码 / 网易验证码 / 同盾 Black-Box 在 WKWebView 中可用并被服务端接受（WebKit 引擎与 Chrome UA 差异需实测）；
  3. 两个账号分区轮换、清空单分区、失败不破坏旧账号；立即退出后的持久化；
  4. 官网续期（隐藏加载 + 等待异步刷新）跨日稳定；Electron 隐藏 BrowserWindow 语义在 WKWebView 中的对应做法；
  5. 原生短信 / 密码网关（或 sidecar）与 `seedSiteCookie` 注入；`SavedLogin.token` 注入 `WKHTTPCookieStore` 免重登；
  6. 导航 / 第三方域 / popup / 下载 / 权限策略不误伤验证组件。
- 失败即采用 Chromium sidecar；同时在 Phase 2 验证 sidecar 打包 / 签名 / 体积预算（Node + Playwright + Chromium，嵌套 helper 单独签名 / 公证），不可行时保留 Electron 一版过渡；禁止为了"纯 Tauri"牺牲登录可靠性。

### 7.4 数据目录迁移（Electron → Tauri）

- **暂存式迁移事务**（不要沿用当前 `migrateLegacyUserData()` 的“`config.env` 存在即返回”门控——中断后会永久跳过其余项）：
  - 在任何核心进程创建文件 / 打开库之前执行；来源候选：`~/Library/Application Support/nio-mate`、`~/Library/Application Support/NIO Mate`（`app.getName()` 与 `productName` 在打包 / 开发可能不同，打包后实测确认）、旧 `nio-dash-plus`；
  - 目标：Tauri identifier 对应目录（默认 `~/Library/Application Support/<identifier>`，Phase 2 确定 identifier，D5）；
  - 步骤：确认来源已关闭（跨应用锁 / 启动拒绝）→ 复制到临时目录（SQLite 用 online backup API，或停写者后同一静默点复制 `data/` 含 WAL/SHM 与 JSON）→ 校验（key 必须随密文一同复制并先验证）→ 写入完成标记（如 `.migration-v1.done`）→ 原子 rename；失败清理临时目录可重试；
  - 迁移项：`config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data/`、`profiles/` 与 SQLite；`NIO_SKIP_LEGACY_MIGRATION=1` 可跳过；保持 `0600` / `0700`；
  - **双写与回滚**：Electron 与 Tauri 是不同应用，单实例锁无法阻止两者先后运行。在两个目录写入状态 / 版本标记，启动时若检测到另一应用的新版本标记则拒绝写或提示；降级路径明确：从 Tauri 目录导出 / 复制回 Electron 目录，或明确警告降级后看不到升级后的数据；增加“升级 → Tauri 写新数据 → 回滚 Electron → 再升级 Tauri”的测试；
  - **注意**：WKWebView Cookie / localStorage 与 Electron Chromium 分区不共享，桌面从 Electron 升级到 Tauri 后**可能需要重新登录一次**（先尝试把 token 注入 Cookie store 免重登）；Docker 的 `session.enc` 格式与桌面不同，不跨端迁移。key 缺失 / 损坏时按 §4.5 矩阵报错，不静默重建。

### 7.5 打包、签名、更新

- 保持 `productName: NIO Mate`、`version`、icon、`public.app-category.utilities`；identifier 待定（优先验证能否保留 `local.niomate.app` 以维持 bundle / 签名身份）。
- 现有 `scripts/sign-mac.mjs` 为 ad-hoc 签名 + 稳定 designated requirement，无公证、无自动更新。
- Tauri 构建需：等价 post-sign `codesign --requirements` 或 Developer ID；若对外发布则补 `notarytool` / stapling / 凭据管理；自动更新作为独立决策（`tauri-plugin-updater` / 签名密钥 / 更新通道）。
- 平台范围当前仅 macOS：是否支持 Windows / Linux 需单独立项（Linux WebKitGTK 与登录行为差异大）。

---

## 8. 数据与兼容性迁移

### 8.1 SQLite

- 新库：由 Rust / TS 共用 DDL 建表；`PRAGMA user_version = 1`。
- 旧库：启动时检测 `user_version`，按版本执行一次性迁移；v0→v1 为幂等的建表 / 校验 + 版本戳；先 `VACUUM INTO` / 文件备份。
- 过渡期：禁止 TS 与 Rust 同时写同一 `nio-mate.db`；影子模式写独立库或导出文件；只做加表 / 加列保持旧 TS 可读。
- 回滚：迁移脚本只做向后兼容变更时，旧 TS 仍可读取；增加“旧 TS 读新库”回滚测试。

### 8.2 JSON 与配置

- 保持全部 JSON 文件名、形状与大小上限；`atomic-write` 升级为写临时文件 + fsync + rename + 目录 fsync。
- 统一 `NIO_*` 变量、别名与遮罩规则；配置写入继续只修改白名单键，不把遮罩占位写回真实值。
- 保留 `public/data` 同步逻辑与 `/data/*` 白名单；备份包格式 `nio-mate-backup` v1 兼容，扩展字段可选。

### 8.3 会话格式

- 读取 / 写入均兼容两种现有 envelope；写入保持原格式，不做静默迁移到新格式（除非带版本头与备份）。
- `session.key` 缺失 / 损坏时**绝不覆盖**——这是相对当前桌面 `loadOrCreateLocalKey` 的有意行为变更（它会在缺失 / 损坏时静默重建），必须在 Phase 1 对齐 TS 或记录为显式差异；错误提示与人工恢复路径写清楚，并纳入迁移 / 回滚测试。
- 新格式（如带 AAD / 版本头）列为未来选项，不在本次迁移中强制。

### 8.4 备份与回滚

- 每次切换前自动备份：SQLite（含 WAL checkpoint）、JSON 快照、配置、session 与 key、旧二进制版本号。
- Rust 二进制保留上一版本；桌面保留 Electron 构建至少一个发布周期；数据库迁移失败自动回退并提示。
- 明确回滚步骤与"降级后数据兼容性"验证测试（含 Tauri→Electron 降级、同时启动保护、scope 归一化后旧数据可见性）。

---

## 9. 测试、影子比对与验收

### 9.1 TS 作为 oracle 与黄金样例

- 现有 111 个用例全部保留；迁移前补齐：app-server 全路由、`nio-desktop-api` / `nio-widget` 签名向量、`nio-change`、`env-file` 往返、`fetch-all` 路由差异、`stock-watch`、充电 / 换电 / 围栏。
- 黄金样例：签名 canonical 串与 MD5、widget 三种模式、AES-GCM 双格式、密码 pepper（UTF-8）/ OAEP、Cookie 解析、`profile` / `vehicleKey`、`dash_auth`、`fetch-log-detail` 截断（32,000 字符）。
- 脱敏真实响应：车辆、换电订单、签到、福利、盲盒、活动、高德、库存。

### 9.2 影子比对

- 工具输入：`TZ`、冻结时间、数据库副本、JSON 数据目录、配置；输出：TS 与 Rust 的表排序快照、API 响应、JSON 文件，规范化后 diff。
- 确定性：TS 写路径中的 `Date.now()` / `new Date` / `randomUUID` 需 clock 注入或 volatile 字段清单归一化；快照用 SQLite online backup 或停写者 + JSON 同点复制，并测试写入期间复制 / 崩溃。
- `fixtures/shadow/`：场景 manifest、脱敏真实快照 + 合成边界、来源 / 脱敏规则、排序与 ID 规范化、浮点 / 时间 / 取整容差、预期输出 schema；比对工具须过**变异校验**（注入已知差异必须失败）。
- 比对范围：`positions`、`drives`、`vehicle_states`、`software_updates`、阶段 2 补能（`energy_sessions` / `energy_samples`）/ 费用 / 围栏、`vehicle_daily`、保留策略、设置、`/api/*` 与 `/data/*`。
- 不一致即失败；浮点容差、时间格式、round 规则在 Phase 1 冻结并对齐。

### 9.3 集成 / 端到端 / 安全

- Rust 单元 + 属性测试 + 临时 SQLite 集成测试；HTTP 契约测试；sidecar 协议测试；`/screen` WebSocket 冒烟。
- Docker：真实 Compose 冒烟（登录、续期、切换、抓取、API、网页端）、升级 / 回滚、72 小时 soak、内存 / 文件描述符。
- 桌面：Phase 2 POC 矩阵；Tauri 窗口 / 托盘 / 菜单 / 通知 / 多屏 / 睡眠唤醒；干净安装与从 Electron 升级；签名验证。
- 安全：登录 WebView IPC 隔离、capability 审核、CSP、文件权限、日志脱敏、sidecar 环境清理、依赖审计。

### 9.4 CI matrix

- 现有 Ubuntu Node 22 job 保留（TS 基线）。
- 新增：Rust `fmt` / `clippy` / `test`（Linux / macOS）；影子比对 job；Docker 构建与冒烟；macOS Tauri 构建 / 最小 e2e；`apps/session` 独立 typecheck 与构建；发布产物校验。

### 9.5 验收清单

- [ ] 现有 React 桌面与 `apps/web` 功能、交互、视觉无回归（含拖拽、地图、图表、托盘面板）。
- [ ] API / 数据 / 文件契约测试全部通过；同一输入影子比对一致。
- [ ] 旧用户升级：配置、SQLite、JSON、会话 key 保留；登录 / 续期可用（桌面 Cookie 需重登时明确提示）。
- [ ] Docker：单镜像 / Compose 升级、备份恢复、回滚、长时间运行稳定；`/screen` 登录可用。
- [ ] 桌面 Tauri：托盘、面板、菜单快捷键、通知、单实例、窗口记忆、隐藏到托盘、自启动、外部链接。
- [ ] 签名 / 公证（若发布）与安装包符合预期；内存与包体达到 Phase 5 基线目标。
- [ ] 许可证与 NOTICE 完整，TeslaMate 复用资产已标注修改。
- [ ] React 源码零改动验收：`git diff <冻结基线> -- src/ apps/web/` 为空（除经批准的例外）。
- [ ] 多账号 / 多车升级隔离：scope 规范化后 `local` / `default` / `account` 历史行与文件仍然可见。
- [ ] Tauri 登录 / 续期 / reauth / Black-Box 与 seed cookie 注入通过。
- [ ] 桌面降级测试（升级 → Tauri → 回滚 Electron → 再升级）通过。
- [ ] 72 小时稳定性 / 内存 / 文件描述符 soak 通过（Docker 与桌面）。
- [ ] MQTT / Home Assistant discovery（若在 Phase 4 交付）主题与 payload 验收通过。

---

## 10. 安全与合规

- **登录隔离**：远程 `nio.cn` WebView 不得注入业务 IPC，不配置 `dangerousRemoteDomainIpcAccess`；Tauri command 只接受结构化参数并校验窗口 label；主窗口配置 CSP。
- **外部链接 / 下载**：opener 仅允许 http/https；登录窗口拒绝下载与权限请求，保持现有导航 guard（同时允许验证所需第三方域）。
- **秘密**：`config.env`、session、key、`login-device.json` 使用 `0700` 目录 / `0600` 文件；key 缺失不重建覆盖（相对当前 Electron 行为为有意变更，见 §4.5）；日志字段白名单脱敏；sidecar 清理 `NIO_WEB_PASSWORD` 等环境；不落盘明文 Cookie。
- **Docker 网页**：保持 `dash_auth` / `dash_view` / Host / Origin / `sec-fetch-site` 校验；反代场景补 HTTPS / Secure Cookie / 真实客户端限流；noVNC 仅对登录发起者。已知现有 `dash_auth` 固定 HMAC、无服务端注销，列为后续加固项。
- **本地 API**：保留 loopback Host / Origin 校验与请求体上限；评估 `/api/config`、`quick-auth`、`backup`、stock-watch 等写入接口的鉴权；`/data/*` 防目录穿越。
- **许可证**：AGPL-3.0-or-later；保留 NIO-Dash MIT 声明与 NOTICE；引入 TeslaMate 代码 / Grafana dashboard 时保留其 NOTICE、标注 modified、不使用 TeslaMate 品牌。Rust crates 需检查许可证兼容性并保留声明。

---

## 11. 风险登记

| # | 风险 | 等级 | 影响 | 缓解 / 触发条件 |
|---|---|---|---|---|
| 1 | WKWebView 无法完成官网登录 / 续期 / Black-Box / 验证码 | 高 | 桌面纯 Tauri 不可行 | Phase 2 闸门；保留 Chromium sidecar；不先承诺删 Electron/Node |
| 2 | TS / Rust 双实现漂移，切换后数据或 API 不一致 | 高 | 统计错误、前端故障 | 契约冻结 + 黄金样例 + 影子比对 CI + 单写者 + 开关回滚 |
| 3 | 阶段 2 未落盘就冻结 schema | 高 | 返工、迁移冲突 | Phase 0 收尾为硬前置；冻结前重新基线；版本化迁移 |
| 4 | SQLite 并发 / 性能 / 数据损坏 | 中高 | 丢数据、延迟 | 单写者、WAL、事务、备份、增量重建、soak 与大数据测试 |
| 5 | Tauri 托盘 / 通知 / 窗口细节与 Electron 不一致 | 中 | 体验回归 | Phase 2 POC；原生胶水；规格测试；可接受降级需 ADR |
| 6 | 登录协议细节（混合 OAEP、pepper 按 UTF-8、URLSearchParams、秒/毫秒） | 中高 | 登录失败 | 固定向量；先保留 Node helper；逐项对照 TS |
| 7 | 侧功能范围膨胀 | 中 | 工期失控 | sidecar / 退役优先；P2 单独立项 |
| 8 | 签名、公证、自动更新、数据目录迁移 | 中 | 用户无法升级 / 权限丢失 | 固定 identifier；稳定 requirement；§7.4 暂存式迁移 + 双目录状态标记 + 跨应用启动拒绝 + 降级测试；保留 Electron 一版 |
| 9 | 前端 WebView / CSP / canvas / Leaflet / dnd 差异 | 中 | 界面或功能异常 | 同源本地 HTTP；Phase 2 验证；视觉与交互回归测试 |
| 10 | NIO 未公开接口变化 | 中 | 抓取 / 登录失败 | 客户端薄层、宽松解析、错误分类、快速补丁机制、契约 fixtures |
| 11 | 许可证 / 署名遗漏 | 低中 | 合规风险 | NOTICE、LICENSE、修改标注、crate 审计 |
| 12 | Phase 0 功能进度 slip 阻塞关键路径 | 中高 | 冻结与全部后续阶段顺延 | Phase 0 出口为硬前置；阶段 2 范围收敛；slip 时先裁决 D8 / D9 降低阻塞 |
| 13 | 桌面数据目录双写 / 回滚导致升级后数据丢失 | 高 | 用户数据分叉 | §7.4 暂存式迁移 + 双目录状态标记 + 跨应用启动拒绝 + 降级测试 |
| 14 | scope 规范化后历史数据不可见 | 中 | 统计缺失 | 兼容读取或一次性回填 + 真实库干跑 + 升级测试 |
| 15 | MQTT 契约无 TS oracle | 中 | Rust 实现与预期不符 | Phase 0 最小 TS 发布器，或按新设计契约 + fixtures + 版本化（D8） |
| 16 | Chromium sidecar 在桌面打包 / 签名 / 体积不可接受 | 高 | 登录回退不可行 | Phase 2 并行验证预算与 PASS/FAIL；保留 Electron 一版或改用原生登录 + seed cookie |
| 17 | 多账号 / 多车升级隔离回归 | 中 | 数据串车 / 丢失 | Phase 4 集成与升级测试；scope / vehicle_id 固定 |

---

## 12. 工期与里程碑（粗略）

假设：1 名熟悉项目的开发者全职（可配合 AI 代理）、范围不扩张、阶段 2 登录方案在 Phase 2 早期确定、不包含阶段 3 全部生态功能（MQTT / Grafana 可作为 Phase 4 可选项）。

| 阶段 | 估计 | 可并行 / 依赖 |
|---|---|---|
| Phase 0（功能收尾） | 与功能进度相关（不计入下表） | 当前进行中；关键路径前置，slip 会推迟冻结 |
| Phase 1（契约冻结） | 1–2 周 | 依赖 Phase 0；Phase 2 POC 可并行 |
| Phase 2（Tauri POC） | 决策关键项 1–2 周；完整验证 2–3 周 | 可与 Phase 1 并行，不占关键路径（若登录闸门 FAIL，关键路径另加 sidecar 工期） |
| Phase 3（Rust 领域核心影子） | 3–5 周 | 依赖 Phase 1 |
| Phase 4（Docker 后端） | 5–8 周 | 依赖 Phase 3；登录 sidecar 边界 |
| Phase 5（Tauri 桌面） | 5–8 周 | 依赖 Phase 2 决策与 Phase 4 核心 |
| Phase 6（收口） | 1–2 周 | 依赖 Phase 4/5 |
| **关键路径合计（不含 Phase 0）** | **约 15–25 周（3.5–6 个月） + 约 10–15% 缓冲** | 不含阶段 3 生态全量与侧功能扩展 |

> 估算仅作排期参考；实际受 Phase 2 闸门、阶段 2 范围、侧功能去留与发布要求影响。

---

## 13. 待决策事项

| # | 决策点 | 建议 | 截止点 |
|---|---|---|---|
| D1 | 桌面登录：WKWebView vs Chromium sidecar | 以 Phase 2 PASS/FAIL 为准；并行验证 sidecar 打包 / 签名 / 体积预算，默认准备回退 | Phase 2 结束 |
| D2 | 桌面前端 origin：本地 HTTP 同源 vs Tauri 自定义协议 | 优先本地 HTTP 同源，最少改动；POC 验证 capability 安全 | Phase 2 |
| D3 | 侧功能去留（福利 / 盲盒 / 签到 / 股票 / 活动 / Radio / 照片 / quick-auth） | 逐项决定 Rust / sidecar 代理 / 退役，作为路由表冻结的前提；不作为核心迁移阻塞 | Phase 1 出口前（原 Phase 4 前） |
| D4 | 平台范围与发布方式 | 先 macOS；Windows / Linux 单独立项；发布要求决定是否公证 / 更新 | Phase 2 |
| D5 | Tauri identifier 与 userData 路径 | 验证能否保留 `local.niomate.app`；写一次性迁移 | Phase 2 |
| D6 | SQLite 驱动与并发模型 | `rusqlite` + 单写者线程 / 队列；备选 `sqlx` | Phase 1 |
| D7 | 旧 `deploy/`（fetcher + nginx、QNAP 脚本） | 收敛到 `apps/session` 单服务形态，legacy 标记退役或提供迁移脚本 | Phase 1 出口前（原 Phase 4） |
| D8 | Postgres / Grafana / Mosquitto | **已按建议收敛**：继续可选、默认关闭；broker 外部优先；Phase 0 不新增 MQTT TS 发布器，MQTT 按“新设计契约（无 TS oracle）”冻结并附 payload / HA discovery fixtures（Phase 1） | 已收敛（Phase 1 冻结） |
| D9 | 数据 schema 语义与阶段 2 字段 | **已裁决（按建议）**：采用阶段 2 落盘表名 `energy_sessions` / `energy_samples` / `geofences` 与收口新增 `energy_backfill_state`，不保留 `charging_processes` / `charges` / `addresses`；`vehicle_states` = driving / charging / parked / swap；`positions` 字段暂不变；作用域 canonical key 与兼容读取在 Phase 1 契约中落地 | 已裁决（Phase 1 写入契约） |
| D10 | 备份范围 | 保持 18 JSON 白名单或扩展到 SQLite / 会话；默认不破坏旧格式 | Phase 1 |
| D11 | 原生登录与 Black-Box 实现 | 初期保留 Node helper / sidecar；Rust 实现需先通过向量 | Phase 4 |
| D12 | 自动更新与公证 | 独立评估；当前无更新机制，不因迁移引入风险 | Phase 5 |
| D13 | 影子比对语料与确定性 | TS 侧注入 clock / TZ + volatile 字段清单，`fixtures/shadow/` 语料 + 变异校验 | Phase 1 |

---

## 14. 下一步行动

1. **Phase 0 已完成（`7c3dbf0`）**：阶段 2 的充电 + 换电会话、围栏 / 电价 / 费用与 Docker 页面已合入；复审 7 项收口 + app-server 路由 / 签名 / 网页模块测试已补齐；表名 / 路由 / 计数已同步进本计划（D9）。
2. **Phase 1 契约冻结已产出（`4291f72`，待评审）**：`docs/contracts/`、`docs/adr/`、`fixtures/`、`scripts/shadow-compare.ts` 与契约守卫测试已就绪；待人工评审后进入 Phase 3。
3. **启动 Phase 2 POC（下一步，可并行）**：在独立分支 / 目录构建最小 Tauri v2 应用，按 §7.3 完成登录、Chromium sidecar 回退与托盘面板 PASS/FAIL 矩阵，产出 ADR。
4. **建立 Rust workspace 骨架与 CI**：先落 `nio-core` / `nio-store` 纯函数与测试，再开 `nio-auth` / `nio-fetch` / `nio-api`。
5. **约定分支与工作树**：冻结后使用独立 worktree / 分支（如 `feat/rust-core`、`feat/tauri-shell`）；TS 与 Rust 不同时写同一数据目录，不在主分支直接混入迁移 WIP。

---

*本文为规划草案，不改变当前 TypeScript 实现与 `docs/architecture-roadmap.md` 的决策记录。*
