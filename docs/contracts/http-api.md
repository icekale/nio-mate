# HTTP API 契约（冻结）

> 2026-12-26：官网登录窗口、`/screen`、`/api/cancel`、`/api/renew/apply`、`dash_view` Cookie 和 `publicState.ownLogin` 已随 Chromium 一起移除；登录只有 `/api/login/code` 与 `/api/login/native`，`/api/renew` 改为用车辆列表接口确认登录是否有效。下文相关条目仅作历史记录。

> 契约版本：`1.0.0` · 基线提交：`main` @ `64537d9` · 状态：Phase 1 冻结
> 配套文件：[http-api.openapi.json](http-api.openapi.json)（app-server JSON 路由的 OpenAPI 3.1.0 描述）；自动化守卫：`scripts/http-contract.test.ts`。

本文档冻结当前 TypeScript 实现的 HTTP 行为，字段、默认值、状态码与错误文本均来自源码，不做推断。文档覆盖两个基准入口；legacy 部署按 D7 退役，不再作为等价基线。接口变更规则见文末 §7。

## 1. 入口与基线

| 入口 | 实现 / 监听 | 契约角色 | 说明 |
|---|---|---|---|
| 桌面 / 内部 app-server | `scripts/app-server.ts`（`startAppServer` / `createAppServices`）；`electron/main.ts` 监听 `127.0.0.1:17659`，端口占用时回退随机端口 | **基准 A** | 打包后的 Electron 应用同源提供 `dist` 静态页、`/api/*`、`/data/*`、`/config*`、`/trigger*`。`app-server.ts` 的 `AppServerOptions.staticDir/dataDir/envFile` 决定静态目录、数据目录与 `config.env`。 |
| Docker 会话 / 网页 | `apps/session/server.ts`；监听容器内 `0.0.0.0:17861`（`apps/session/compose.yaml` 默认只发布到宿主机 `127.0.0.1:17861`） | **基准 B** | 登录状态机（fork `browser.ts` worker）、`/api/session`、`/screen` WebSocket、`/auth/login` 与 `dash_auth`/`dash_view` 鉴权；其余 `/api/*`、`/data/*` 经 `apps/session/workspace.ts` 的 `Workspace` 转给同进程内的 `createAppServices`。直接以 `web/`（`apps/web`）提供静态页。 |
| legacy `fetch-all.ts --serve` + nginx + QNAP | `scripts/fetch-all.ts --serve`（`NIO_FETCH_HOST` 默认 `127.0.0.1`、`NIO_FETCH_PORT` 默认 `8787`）、`deploy/nginx.conf`、`deploy/qnap-setup.sh`、`deploy/qnap-cron-fetch.sh`、`deploy/docker-compose.yml`、`deploy/Dockerfile.fetcher` | **已弃用（D7 退役）** | 不是等价基线：fetcher 无鉴权、nginx 只代理部分路由（`/api/fetch-*`、`/api/config*`、`/api/fetch-log`、`/api/card-layout`、`/api/geocode/reverse`、`/data/`）、`Dockerfile.fetcher` 缺少 `COPY src`、QNAP 脚本仍是旧目录约定。不进入 OpenAPI 与影子比对，后续按 D7 收敛到 `apps/session` 单服务形态后删除。 |
| Vite dev server | `vite.config.ts`，端口 `5173` | **仅开发** | 把部分 `/api/*` 代理到 `127.0.0.1:8787`（未列全），不是契约入口，也不代表生产路由。 |

**流式 / WebSocket 决策**：全仓没有 SSE / `EventSource`，不新增 SSE 端点；前端对运行状态使用普通 `fetch` 轮询。唯一的 WebSocket 是 Docker 入口的 `/screen`（登录画面，见 §4）。除此之外所有端点均为普通 HTTP 请求 / 响应。

## 2. 通用约定（app-server）

### 2.1 JSON 信封与错误形状

- JSON 响应统一 `Content-Type: application/json; charset=utf-8`，体为 `JSON.stringify`。
- 绝大多数成功响应是 `{ ok: true, ...字段 }`。以下路由是明确例外：
  - `GET /api/stock-watch`、`POST /api/stock-watch/check`、`POST /api/stock-watch/ack-alert` 直接返回 `StockWatchState`（`{ items, pollSec, cookieConfigured, tokenConfigured }`），没有 `ok`；`PUT /api/stock-watch/auth` 返回 `{ ok: true, state }`，`PUT /api/stock-watch/poll-sec` 返回 `{ ok: true, pollSec, state }`。
  - `/api/card-layout` GET 直接返回布局对象（文件不存在或为空时为 `{}`）；PUT 返回 `{ ok: true }`。
  - `/api/vehicle-photos/{angle}` GET 返回图片字节（`image/png`、`image/jpeg`、`image/webp`），不是 JSON。
  - `/api/car-images/{key}` GET 返回图片字节（`image/webp`），不是 JSON。
  - `/data/*` 返回原始文件内容（按扩展名决定 MIME）。
  - `/api/config` GET 返回 `{ ok: true, path, vehicle, change, general, map }`；`/config*` 是它的别名路径前缀。
- 错误统一 `{ ok: false, error: string }`，特例：
  - `/trigger*` / `/api/fetch-*` 的 500 还带 `target`：`{ ok: false, target, error }`。
  - `/api/quick-auth` 在校验失败时可能带 `result`：`{ ok: false, error, result }`（`result` 为 `QuickAuthResult`，含 `warnings`）。
  - `/api/backup` GET 成功包是 `{ ok: true, format: "nio-mate-backup", version: 2, exportedAt, files }`；POST 成功是 `{ ok: true, imported: string[] }`。
- 常见 `error` 取值（原文）：`not_found`、`method_not_allowed`、`forbidden`、`internal_error`、`invalid_lat_lng`、`amap_geocode_failed`、`osm_geocode_failed`、`unknown_angle`、`invalid_body`、`not_found`（照片等），以及中文校验文本（见各路由）。
- 最外层 `try/catch`（`scripts/app-server.ts`）在未发送响应头时返回 500 `{ ok: false, error: "internal_error" }`；部分路由自行捕获并返回具体错误文本（备份、配置、布局、地理编码等）。

### 2.2 响应头

| 范围 | 头 | 值 / 规则 |
|---|---|---|
| app-server JSON 写路由（见 §3） | `Cache-Control` | `no-store, no-cache, must-revalidate`。由 `noCache(res)` 设置，覆盖：`/api/fetch-log` 与 `/fetch-log`、`/api/storage-files`、`/api/checkin-history`、`/api/tray`、`/api/analytics`、`/api/drives` 与 `/api/drives/{id}`、`/api/vehicle-states`、`/api/software-updates`、`/api/energy-summary`、`/api/energy-sessions` 与 `/api/energy-sessions/{id}` 与 `/api/energy-sessions/{id}/cost`、`/api/geofences` 与 `/api/geofences/{id}`、`/api/car-settings`、`/api/global-settings`、`/api/welfare` 与 `/api/welfare/refresh`、`/api/backup`、`/api/auth-slots`、`/api/quick-auth`、`/api/geocode/reverse`、`/data/*`、`/api/card-layout`、`/api/stock-watch*`、`/data/stock-watch.json`、`/api/vehicle-photos*`（照片 handler 的 `send` / 图片响应也写 `no-store`）。 |
| app-server 未设置 `Cache-Control` 的 JSON 路由 | — | `/health`、`/api/config*` / `/config*`、`/trigger*` / `/api/fetch-*`（以及未匹配的 404/405；但已进入上述路由后的 405 会保留已设置的 `no-store`）。Electron 加载静态页不依赖缓存头。 |
| app-server 静态与 `/data/*` 文件 | `Cross-Origin-Resource-Policy` | `same-origin`（`serveFile`），随文件响应发送；MIME 按扩展名映射：`.html`、`.js`、`.css`、`.json`、`.svg`、`.webp`、`.png`、`.ico`、`.woff2`，其他为 `application/octet-stream`。静态 SPA 不设 `Cache-Control`；`/data/*` 在 `serveFile` 前调用 `noCache`。 |
| app-server 全局 | CSP / CORS | 不设置 CSP、CORS 或 `X-Content-Type-Options`；仅 `startAppServer` 的 Host / Origin 守卫（见 §2.3）。 |
| Docker session 全局（`apps/session/server.ts`） | `Cache-Control` | 默认 `no-store`。静态图片（MIME 以 `image/` 开头）改为 `private, max-age=86400`。 |
| Docker session 全局 | `X-Content-Type-Options` | `nosniff`。 |
| Docker session 全局 | `Referrer-Policy` | 未通过密码校验、且是 GET 非 `/api/` 页面时 `same-origin`；其他响应 `no-referrer`。 |
| Docker session 全局 | `Content-Security-Policy` | 默认：`default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; img-src 'self' data: blob:; connect-src 'self' ws://<hostHeader> wss://<hostHeader>`（`<hostHeader>` 取请求 Host，缺省 `127.0.0.1:17861`）。`GET /modules/index.html` 覆盖为：`default-src 'self'; base-uri 'none'; frame-ancestors 'self'; form-action 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://*.tile.openstreetmap.org https://*.is.autonavi.com; connect-src 'self'`。`GET /tray.html`（Mac 菜单栏面板和小组件，仅 Rust 核心）另外允许 `https://*.nio.com` 的图片和音频，以及请求 `https://gateway-front-external.nio.com`。登录页 / 401 / 429 页覆盖为：`default-src 'none'; img-src 'self'; manifest-src 'self'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'`。 |
| Docker session Cookie | `Set-Cookie` | 登录成功（303）：`dash_auth=<HMAC>; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000`；`authToken()` = `HMAC-SHA256(NIO_WEB_PASSWORD, "nio-mate-web-auth-v1")` 的十六进制。发起登录（202）：`dash_view=<owner>; HttpOnly; SameSite=Strict; Path=/; Max-Age=300`，`owner = randomBytes(32).toString('hex')`。 |

### 2.3 守卫与鉴权

**app-server（`startAppServer`）**
- 默认监听 `127.0.0.1`。当 `host === "127.0.0.1"` 时，所有请求先检查：`req.headers.host === "127.0.0.1:<socket.localPort>"`，且若带 `Origin`，必须等于 `http://<hostHeader>`；否则 403 `{ ok: false, error: "forbidden" }`，在 `services.handle` 之前返回。Electron 显式传 `host: "127.0.0.1"`。
- 无 API Token / Cookie 鉴权；桌面 / 内部入口依赖本机回环 + Host/Origin 守卫。Docker 通过 `createAppServices` 直接挂载，**不经过** `startAppServer` 的 Host 守卫，由 §4 的 Docker 守卫替代。
- 静态文件路径解析后必须位于 `staticDir` 下（`path.resolve(filePath).startsWith(path.resolve(staticDir) + path.sep)`），否则 403 `{ ok: false, error: "forbidden" }`。

**Docker session（`apps/session/server.ts`）**
- Rust 核心：有 `owner.json` 即 `authRequired = true`，`NIO_WEB_PASSWORD` 只用来创建账户和重设密码，见 [ADR 0042](../adr/0042-owner-account.md)。旧版：`NIO_WEB_PASSWORD` 去空白后非空即 `authRequired = true`。
- 没有账户时：`Host` 为本机、没有经过反向代理、连接也来自本机（回环、自己的地址或容器网络的网关）时照常使用；其他的 `/api/*`、`/data/*` 一律 403 `{}`，页面是创建账户页（200，仅限局域网且没有任何记录）或说明页（403）。
- `localRequest(req)`（HTTP 与 WebSocket 共用）：
  - 未启用密码时：Host 必须是 `127.0.0.1:17861` 或 `localhost:17861`；若带 `Origin`，必须是 `http://<Host>`。
  - 启用密码时：必须有 Host；`sameOrigin(req)` 要求 `Origin` 缺省，或等于 `http://<Host>` / `https://<Host>`。
  - `sec-fetch-site` 只允许缺省、`none`、`same-origin`；例外：`GET /` 且 `sec-fetch-mode: navigate`。
  - `localRequest` 失败：HTTP 返回 403 `{}`；WebSocket 升级直接 `socket.destroy()`。
- `mayAccess(req)`：未启用密码直接通过；否则要求 `dash_auth` Cookie 与 `authToken()` 长度相同且 `timingSafeEqual`。
- 密码门（启用密码时）：除已先行处理的 `GET/POST /health`、`POST /auth/login` 与两个图标 `GET /icon.svg`、`GET /apple-touch-icon.png`、应用清单 `GET /manifest.webmanifest`（手机添加到主屏幕时读取，不带 Cookie）和登录页的插画 `GET /road.svg` 外，未通过 `mayAccess` 时：`/api/*` 返回 401 `{ error: "unauthorized" }`；其他路径返回 200 HTML 登录页（`loginPage()`，CSP 使用登录页覆盖值）。
- `mayView(req)`：`dash_view` Cookie 值等于当前 `owner`（登录发起者）；用于 `/api/cancel`、`/screen` 与 `publicState.ownLogin`。
- `sameOrigin(req)`：`Origin` 缺失视为同源（`localRequest` 中另有限制）；否则必须是 `http://<Host>` 或 `https://<Host>`。
- **同源写检查**（两条独立路径）：
  - 代理写入（非 session 路由的 `/api/*` 与非 GET 的 `/data/*`）：`req.method !== 'GET'` 时必须 `Origin === http://<Host> || Origin === https://<Host>`，否则 403 `{}`；随后 `phase !== 'idle'` 返回 409 `{ error: "正在更新车辆，请稍后重试" }`。
  - session 写路由（`/api/{login,renew,verify,select,cancel,logout}`）：必须 `POST` + `Origin` 存在 + `sameOrigin(req)` + `X-Dash: 1`，否则 403 `{}`；除 `/api/cancel` 外还要求 `phase === 'idle' && !workspace.busy`，否则 409 `{}`。`workspace.busy` = `services?.isWriting()` 或任一拉取 / 签到 / 福利 / 库存任务运行中（`isFetchRunning().all`、`currentCheckin()`、`currentWelfare()`、`isStockWatchRunning()`）。
- 登录限流：按 `req.socket.remoteAddress` 统计，10 次失败 / 10 分钟窗口；请求带 `CF-Connecting-IP`（Cloudflare Tunnel）时按「连接地址 + 该访客地址」统计，IPv6 取 /64，同一连接地址的这类请求合计 100 次（Rust 核心，见 [ADR 0030](../adr/0030-cloudflare-tunnel.md)）；到达上限返回 429 HTML（登录页含错误文案）+ `Retry-After` 秒数 + 登录页 CSP。
- `/screen` WebSocket 升级条件（见 §4）：`req.url === '/screen'`、`localRequest(req)`、`Origin` 存在且 `sameOrigin(req)`、`phase === 'login'`、`mayView(req)`、当前无其他 viewer；任一不满足则直接销毁 socket。
- 只读 API Token：当前未实现，本契约不包含；访问控制仅上述 Host/Origin、`NIO_WEB_PASSWORD`、访客密码与 Cookie。
- 家庭成员（以前叫访客，Rust 核心，见 [ADR 0028](../adr/0028-visitors.md)）：`dash_auth` 也可以是他们的随机凭据。每个请求按 `crates/nio-api/src/access.rs` 的列表检查级别，级别不够或没有列出的返回 403 `{ ok: false, error: "你没有这项权限，请联系管理员" }`。没有勾选的车按不存在处理（409，`/api/select` 为 404）。`/data/vehicle.json`、`/data/change.json`、`/api/tray`、`/api/fetch-log` 和 `/api/dispatch` 的回答按级别删减，`/api/notifications` 只返回能看的提醒。

以下 `/__internal/*` 路由只存在于 Node 服务，常驻 sidecar 移除后不再被 Rust 使用。`POST /__internal/fetch-log` 由 `scripts/app-server.ts` 提供，用于追加 `fetch-log` 条目（Phase 6 起 Rust 任务直接写作用域内的 `fetch-log.json`，不再调用此路由；`{ slot, level, message, detail? }`，`detail` 为可选对象）；`POST /__internal/mystery-box-blackbox` 同样仅回环，供 Rust 福利模块请求 Node 侧生成同盾 Black-Box（`{ planId?, channel? }` → `{ ok, blackbox }` 或 `{ ok: false, error }`）；Rust 代理不转发 `/__internal/*`。

### 2.4 请求体上限

所有 JSON 类请求体按 UTF-8 读取并 `JSON.parse`；app-server 不校验 `Content-Type`。超限行为因路由而异（与源码一致）：

| 用途 / 路由 | 字节上限 | 源码来源 | 超限结果 |
|---|---:|---|---|
| 备份包导入 `POST /api/backup` | 268,435,456（256 × 1024 × 1024，见 ADR 0014；超限返回 413 `{ ok: false, error: "文件过大，或没有传完整" }`。下文为 v1 的 20,000,000） | `scripts/app-server.ts` 局部 `readBodyLimited` 默认 `limit = 20_000_000`（`readBackupBundle` 导出时单文件也限制 `size <= 20_000_000`） | 400 `{ ok: false, error: "备份文件过大" }` |
| 车辆照片上传 `PUT /api/vehicle-photos/{angle}` | 12,582,912（12 × 1024 × 1024） | `scripts/vehicle-photos.ts` `MAX_BYTES` | 413 `{ ok: false, error: "图片超过 12 MB" }`（`Content-Length` 预检或实际读取超限都会触发） |
| 快速更新 `POST /api/quick-auth` | 1,048,576（1024 × 1024） | `scripts/app-server.ts` 内联 `readBodyLimited(req, 1024 * 1024)` | 400 `{ ok: false, error: "请求格式不对" }` |
| 内部拉取日志 `POST /__internal/fetch-log`（仅 sidecar 回环，不经代理暴露） | 3,145,728（3 × 1024 × 1024） | `scripts/app-server.ts` `INTERNAL_LOG_BODY_BYTES` | 400 `{ ok: false, error: "bad_request" }` |
| 内部盲盒指纹 `POST /__internal/mystery-box-blackbox`（仅 sidecar 回环，不经代理暴露） | 65,536（64 × 1024） | `scripts/app-server.ts` `INTERNAL_BLACKBOX_BODY_BYTES` | 400 `{ ok: false, error: "bad_request" }`（解析失败回退 `未能生成同盾 Black-Box`） |
| 库存监控 `PUT /api/stock-watch/auth`、`PUT /api/stock-watch/poll-sec` | 524,288（512 × 1024） | `scripts/stock-watch-api.ts` `MAX_STOCK_BODY_BYTES`（经 `scripts/http-body.ts` `readBodyLimited`） | 413 `{ ok: false, error: "请求体过大" }` |
| 配置写入 `PUT /api/config/{section}`、`PUT /config/{section}` | 262,144（256 × 1024） | `scripts/env-config-api.ts` `MAX_CONFIG_BODY_BYTES` | 413 `{ ok: false, error: "请求体过大" }` |
| 卡片布局 `PUT /api/card-layout` | 65,536（64 × 1024） | `scripts/card-layout-api.ts` `MAX_LAYOUT_BODY_BYTES` | 413 `{ ok: false, error: "请求体过大" }` |
| 车辆 / 全局设置 `PUT / POST /api/car-settings`、`/api/global-settings` | 65,536（64 × 1024） | `scripts/app-server.ts` 内联 `readBodyLimited(req, 64 * 1024)` | 400 `{ ok: false, error: "备份文件过大" }`（复用同一 `readBodyLimited` 错误文本） |
| 补能费用覆盖 `PUT / POST /api/energy-sessions/{id}/cost` | 65,536（64 × 1024） | `scripts/app-server.ts` `readJsonObject(req, 64 * 1024)` | 400 `{ ok: false, error: "请求内容格式不正确" }` |
| 地理围栏 `POST /api/geofences`、`PUT / POST /api/geofences/{id}` | 65,536（64 × 1024） | `scripts/app-server.ts` `readJsonObject(req, 64 * 1024)` | 400 `{ ok: false, error: "请求内容格式不正确" }` |
| Docker 登录表单 `POST /auth/login` | 4,096（4 KB） | `apps/session/server.ts` `readRequestBody` 的 `size > 4096` | `req.destroy()`，Promise 拒绝后返回 400 `{}` |

说明：`scripts/http-body.ts#readBodyLimited` 先看 `Content-Length`，再在累积时限制；app-server 局部同名函数只按实际字节限制。`readJsonObject` 把 JSON 解析失败、非对象（数组 / null）与超限都折叠为 `请求内容格式不正确`。

### 2.5 多车寻址与作用域

- **app-server / 桌面**：可以没有 `X-Vehicle` 头；Mac 应用的主窗口会写明显示的是哪辆车，菜单栏换车以后、窗口更新以前，改的仍是那一辆。没有写时：作用域来自桌面会话 `activeSession()`（`scripts/nio-session.ts`）：
  - `profile = currentProfileName()`，即 `activeSession()?.login?.profile ?? "local"`。
  - `vehicleId = activeSession()?.login?.vehicleId ?? "default"`。
  - 按 `(profile, vehicleId)` 隔离：`/api/drives`、`/api/drives/{id}`、`/api/vehicle-states`、`/api/software-updates`、`/api/energy-summary`、`/api/energy-sessions*`、`/api/geofences*`、`/api/car-settings`。
  - 只按 `profile`：`/api/checkin-history`、`/api/analytics`。
  - 全局：`/api/global-settings`。
  - `/api/tray` 读 `activeSession()?.login` 与文件快照；`/api/fetch-log`、`/api/storage-files`、`/api/welfare`、`/api/backup` 等不按车辆过滤。
  - 文件 / SQLite 的 `"local"` / `"default"` / `"account"` 作用域统一规则由 SQLite 契约与 D9/Phase 1 作用域裁决继续约束；本契约冻结当前 API 的取值来源。
- **Docker / `apps/session`**：
  - 当前车辆键 `key = vehicleKey(login, login.vehicleId ?? "account")`，定义在 `apps/session/account.ts`：`sha256(login.profile + ":" + id).digest("hex").slice(0, 24)`（`id` 为 `login.vehicleId`，为空时取字面量 `"account"`）；车辆 ID 本身不离开服务端。`publicState.session.workspaceKey` 使用同一计算。
  - 除 session 路由外的 `/api/*` 与 `/data/*` 请求必须带 `X-Vehicle: <key>`，可以是任何一个有效账号里的车，请求就按那个账号和那辆车处理；缺少或找不到这辆车时返回 409 `{ error: "当前车辆已切换，请刷新页面" }`。见 [ADR 0027](../adr/0027-several-accounts.md)。
  - 签到、福利和库存提醒的路由总是按蔚来账号处理：这辆车不属于蔚来时，用显示在前的蔚来账号。
  - `X-Account: <account key>` 可以指明另一个账号，值取自 `/api/session` 的 `accounts[].key`；例如读写某个账号的自动签到开关。
  - 例外：`GET /api/car-images/{key}` 和 `GET /api/vehicle-photos/{angle}?vehicle=<key>` 的地址已写明车辆，不要求 `X-Vehicle`。
  - 车辆切换：`POST /api/select` 的 `X-Vehicle` 是目标车辆，未匹配返回 404 `{}`。它立即生效，不等正在进行的读取，并设置 `nio_car` Cookie（`HttpOnly; SameSite=Lax`，一年）；每个浏览器按自己的 Cookie 显示车辆，没有 Cookie 的显示最近一次选的车。带 `X-Desktop: 1` 的请求不看也不设 Cookie，连接服务器的 Mac 版（`X-Client: 1`）除外。
  - `X-Dash: 1`：session 写路由（§4）必需的防 CSRF 头；与 `X-Vehicle` 可同时发送。`/api/session`、`/health`、静态资源不要求 `X-Vehicle`。

## 3. app-server 路由表

方法、路径、别名与状态码以 `scripts/app-server.ts` 及其调用的 handler 为准。路径参数均为单段；无效百分号编码的 `id` 返回 400 `{ ok: false, error: "请求路径无效" }`。`/health`、`/api/fetch-log`、`/fetch-log`、`/api/storage-files` 的实现不检查 HTTP method（任何方法均命中）；本表按实际使用记为 GET。

### 3.1 健康、日志、存储、统计、静态与兜底

| 方法 | 路径 / 别名 | 查询 / 请求体 | 响应 JSON（成功） | 状态码与要点 |
|---|---|---|---|---|
| GET（不校验 method） | `/health` | — | `{ ok: true, running: { all, vehicle, change }, at }` | 200；`running` 来自 `isFetchRunning()`。 |
| GET（不校验 method） | `/api/fetch-log`、`/fetch-log` | `brief=1`（可选，仅 Rust 核心）：每种 `slot` 只返回最近一条，`detail` 为 `null`，`logCount` 仍是总数 | `FetchLogSnapshot`：`{ ok: true, at, logCount, logLimit: 500, schedule: { vehicle, change, checkin, stock_watch, welfare }, running: { all, vehicle, change, checkin, stock_watch, welfare }, logs: FetchLogEntry[] }` | 200；`logs` 最新在前（快照内部反转）；`no-store, no-cache, must-revalidate`。 |
| GET（不校验 method） | `/api/storage-files` | — | `StorageFilesSnapshot`：`{ ok: true, dataDir, userDataDir, envFile, files: StorageFileEntry[] }` | 200；`StorageFileEntry = { id, label, path, kind: "config" \| "data", exists, sizeBytes, modifiedAt }`；含 `config.env`、`app.log`、`crash.log`、`card-layout.json`、已知数据文件以及数据目录内其他 `*.json`。 |
| GET | `/api/checkin-history` | — | `{ ok: true, history: CheckinHistoryRecord[], summary: AnalyticsSummary }` | 200；`history` 每项 `{ day, checkedIn, continuousDays, source, at }`；SQLite 为空时回退读取 `checkin-history.json`（旧 snake_case 字段映射）。 |
| GET | `/api/tray` | — | `TrayDashboard`（`ok: true`；见 OpenAPI `TrayDashboard`） | 200；聚合车辆、签到、福利、轮询与最近 4 条日志；`cars` 是所有账号里每辆车最近一次的读数，不含位置；`checkin` 是当前账号的签到，`checkins` 是每个蔚来账号各一份，另有 `account` 和 `title`；用访客密码读取时有 `access`；`noCache`。 |
| GET | `/api/analytics` | — | `{ ok: true, summary: AnalyticsSummary }` | 200；`AnalyticsSummary = { profile, checkinDays, checkedInDays, lastCheckinDay, orders, snapshots, notifications, latestSnapshotAt }`。 |
| GET | `/api/drives` | — | `{ ok: true, drives: Drive[] }` | 200；默认最多 200 条（`listDrives` 默认值）；按 `startAt` 降序。 |
| GET | `/api/drives/{id}` | path `id` | `{ ok: true, drive: Drive, positions: DrivePosition[], track: TrackPoint[], measured: TripEnergy \| null }` | 200；`measured` 为蔚来测得的同一段行程（起止都相差 10 分钟以内），字段见 `/api/trip-energy`；`DrivePosition = { sampledAt, lat, lng, soc, rangeKm, mileage, vehicleState, chargeState }`，按时间升序，跳过无效 GPS；`track` 为蔚来记录的同一段路，约 10 秒一个点，没有或不完整时为空数组，`TrackPoint` 与 `DrivePosition` 相同，另有 `speed`（km/h）、`power`（kW，低于 0 为回收）、`height`（米，按地形估算）、`assist`（辅助驾驶状态：0 自己开、1 自适应巡航、2 Pilot、3 高速 NOP+、4 城区 NOP+），`soc` 等为 `null`；404 `{ ok: false, error: "not_found" }`；400 路径无效；405 其他方法。 |
| GET | `/api/vehicle-states` | — | `{ ok: true, states: VehicleState[] }` | 200；`VehicleState = { id, profile, vehicleId, state, startAt, endAt }`；默认最多 500 条，返回按 `startAt` 升序（先降序取数再反转）。 |
| GET | `/api/software-updates` | — | `{ ok: true, updates: SoftwareUpdate[] }` | 200；`SoftwareUpdate = { id, profile, vehicleId, version, startAt, endAt }`，`startAt` 为装好后第一次采样的时间；默认最多 100 条，按 `startAt` 降序。 |
| GET | `/data/{name}` | path `name` | 原始文件字节（MIME 按扩展名），无 JSON 信封 | `noCache`；`Cross-Origin-Resource-Policy: same-origin`；`..` 被移除（`replace(/\.\./g, "")`）；特殊映射：`checkin.json` → `getCheckinFile()`、`last-fetch-checkin.json` → `getCheckinMetaFile()`、`welfare.json` → `getWelfareFile()`，其余 `path.join(dataDir, name)`；文件不存在或非普通文件 → 404 `{ ok: false, error: "not_found" }`。Docker 入口另有白名单（§4）。 |
| GET | `/data/stock-watch.json` | — | 原始 `stock-watch.json`（`application/json; charset=utf-8`） | 由 `scripts/stock-watch-api.ts` 特判，走 `noCache`；文件不存在 → 404 `{ ok: false, error: "not_found" }`；Docker 白名单包含此路径。 |
| GET | `/` 及非 `/api/`、非 `/config*` 的 GET 路径 | — | 静态文件（`dist` / `web`）或 `index.html`（SPA fallback） | 200 + CORP `same-origin`；路径越界 403 `{ ok: false, error: "forbidden" }`；文件缺失时回退 `index.html`；静态目录也没有则 404 `not_found`。 |
| GET / 其他 | `/api/{path}`（未匹配任何 `/api/*` 路由） | — | GET/HEAD：404 `{ ok: false, error: "not_found" }`；其他方法：405 `{ ok: false, error: "method_not_allowed" }` | 兜底行为；`/api/*` 的 GET 不回落静态。 |

### 3.2 车辆日志设置、补能会话与地理围栏

| 方法 | 路径 | 查询 / 请求体 | 响应 JSON | 状态码与要点 |
|---|---|---|---|---|
| GET / PUT / POST | `/api/car-settings` | PUT/POST body（≤65,536 字节）：`{ usableKwh?: number, lfpBattery?: boolean, preferredRange?: "rated" \| "ideal" }`；仅接受 `usableKwh > 0 && < 1000`、布尔、两枚举值，其余字段静默忽略 | `{ ok: true, settings: CarSettings }`，GET 另有 `measuredKwh`（按蔚来的读数，当前电池满电多少度，没有时为 `null`）；`CarSettings = { usableKwh: number \| null, lfpBattery: boolean, preferredRange: "rated" \| "ideal", updatedAt: number \| null }` | GET 200（无记录默认 `{ usableKwh: null, lfpBattery: false, preferredRange: "rated", updatedAt: null }`）；PUT/POST 200；JSON 解析 / 超限错误 400 `{ ok: false, error }`；其他方法 405 `method_not_allowed`。 |
| GET / PUT / POST | `/api/global-settings` | PUT/POST body（≤65,536 字节）：`{ unitOfLength?: "km" \| "mi", unitOfTemperature?: "C" \| "F", preferredRange?: "rated" \| "ideal", themeMode?: "light" \| "system" \| "dark", language?: string }`；忽略未知 / 非法值，`language` 去空白后非空才写入 | `{ ok: true, settings: GlobalSettings }`；`GlobalSettings = { unitOfLength, unitOfTemperature, preferredRange, themeMode, language }` | GET 200（默认 `km` / `C` / `rated` / `system` / `zh`）；PUT/POST 200；400 `{ ok: false, error }`；其他方法 405。 |
| GET | `/api/energy-summary` | query：`kind=charge\|swap`，`from`、`to`（非负十进制整数毫秒；空串视为缺省；两者都传且 `to <= from` 无效） | `{ ok: true, summary: EnergySummary }`；`EnergySummary` 为 12 个汇总字段 + `from`、`to`、`currency: "CNY"`、`avgCostPerKwh`、`monthly: (EnergySummaryBucket & { month: string })[]` | 200；非法 `kind` → 400 `{ ok: false, error: "无效的能源类型" }`；非法时间 → 400 `{ ok: false, error: "时间范围无效" }`；非 GET → 405 `method_not_allowed`；读取前调用 `ensureEnergyBackfilled(scope)`。 |
| GET | `/api/energy-sessions` | query：同上 `kind/from/to`，另 `limit`（1–500，默认 100）、`offset`（≥0 安全整数，默认 0） | `{ ok: true, sessions: EnergySession[], total, limit, offset }`；包括按蔚来的行程推算的充电（`source` 为 `trips`，`startAt` / `endAt` 是前后两段行程之间的范围，坐标和地址是前一段行程的终点，费用按那里的围栏电价估算，见 [ADR 0033](../adr/0033-earlier-charge-costs.md)），以及没有记录到、但有付款订单的充电（`source` 为 `charge_order`，`startAt` 是下单时间，没有 `endAt`；前后行程对得上时有电量，否则 `energyKwh` 为 `null`，见 [ADR 0051](../adr/0051-charge-orders.md)） | 200；非法筛选 400（同上）；非法分页 400 `{ ok: false, error: "分页参数无效" }`；非 GET → 405。 |
| GET | `/api/energy-sessions/{id}` | path `id` | `{ ok: true, session: EnergySession, samples: EnergySample[] }` | 200；`EnergySample = { sampledAt, powerW, soc, rangeKm, insideTemp, outsideTemp }`；400 路径无效；404 `not_found`；405 其他方法。 |
| PUT / POST | `/api/energy-sessions/{id}/cost` | path `id`；body（≤65,536 字节，JSON 对象）：`{ cost: number \| null, notes?: string \| null }`；`cost` 必填，范围 `0..1e9` 或 `null`（清除手动费用）；`notes` 去空白后 ≤500 字符，空串存为 `null` | `{ ok: true, session: EnergySession }` | 200；`cost` 缺失 / 非法 → 400 `{ ok: false, error: "费用必须是非负数字" }`；备注非法 → 400 `{ ok: false, error: "备注过长" }`；请求体格式错误 → 400 `请求内容格式不正确`；404 `not_found`；其他方法 405。费用按 `manual > order > geofence > none` 重算 `costSource`；推算的充电（`id` 以 `nio-` 开头）同样可以填写。 |
| GET / POST | `/api/geofences` | POST body（≤65,536 字节）：`{ name (trim 1–80), lat (-90..90), lng (-180..180), radiusM (>0 且 <=100000), costPerKwh?, costPerMinute?, sessionFee? (0..100000，缺省 0), tariffs? (分时电价), notify?, parking? (停车规则，`null` 清除；两者见 [sqlite.md](sqlite.md) §4.14.1), notes? (string \| null，trim <=500，空串/null 存 null) }`；POST 必填 `name`、`lat`、`lng`、`radiusM` | GET：`{ ok: true, geofences: Geofence[] }`；POST：201 `{ ok: true, geofence: Geofence }`；`Geofence` 含 `id`（`geo-<uuid>`）、`profile`、`vehicleId`、输入字段、`createdAt`、`updatedAt` | GET 200；POST 201；校验失败 → 400 `{ ok: false, error: "地理围栏参数无效" }`；JSON 解析失败 → 400 `请求内容格式不正确`；其他方法 405。 |
| PUT / POST / DELETE | `/api/geofences/{id}` | path `id`；PUT/POST body（≤65,536 字节）为部分字段，至少一个识别字段；`notes: null` 清除备注 | PUT/POST：`{ ok: true, geofence: Geofence }`；DELETE：`{ ok: true, id }` | 200；400（`地理围栏参数无效` / `请求内容格式不正确` / 路径无效）；404 `not_found`；405；PUT/POST/DELETE 之外方法 405。 |

### 3.3 福利、备份、库存监控、车辆照片、快速认证、认证槽、地理编码、布局、配置与触发

| 方法 | 路径 / 别名 | 查询 / 请求体 | 响应 JSON | 状态码与要点 |
|---|---|---|---|---|
| GET | `/api/welfare` | — | `{ ok: true, welfare: WelfareSnapshot \| null }` | 200；读取 `welfare.json` 中 `snapshot`（无文件或格式不符为 `null`）；`X-Account` 指明乐道账号时读 `welfare-onvo.json`，另有 `finished` 和 `daily`；指明萤火虫账号时读 `welfare-firefly.json`，只有 `checkin` 和 `season`；字段见 OpenAPI `WelfareSnapshot`。 |
| POST | `/api/welfare/refresh` | — | `{ ok: true, welfare: WelfareSnapshot }` | 200；调用 `runWelfareOnce()` 并 `notify()`；失败 400 `{ ok: false, error }`（错误文本或 `福利检查失败`）。 |
| GET | `/api/backup` | — | `{ ok: true, format: "nio-mate-backup", version: 2, exportedAt, files }` | 200；18 个白名单文件（见下）；每个文件存在且 ≤20,000,000 字节才读取并 `JSON.parse`，失败跳过。 |
| POST | `/api/backup` | 现行规则见 [ADR 0014](../adr/0014-backup-v2-database.md)：上限 256 MB，另有 `database`；不在账号里的车恢复为老伙伴，回答多一项 `companion: true`。以下为 v1：body（≤20,000,000 字节）：`{ files: Record<string, unknown> }`（备份包格式） | `{ ok: true, imported: string[] }` | 200；只恢复白名单内、值为对象（`fetch-log.json` 必须是数组）的条目，原子写回对应文件；未识别 / 空值跳过；无任何可恢复项 → 400 `{ ok: false, error: "备份中没有可恢复的数据" }`；`files` 缺失 / 非对象 → 400 `{ ok: false, error: "备份缺少 files" }`；整体非对象 → `备份格式不正确`；JSON / 大小错误 → 400 对应 message；其他方法 405。 |
| GET | `/api/stock-watch` | — | `StockWatchState`（直接返回，无 `ok`）：`{ items, pollSec, cookieConfigured, tokenConfigured }` | 200；`items` 每项含 `id/name/ok/status/label/detectedText/evidence/responseFingerprint/goodsName/at/error/url/alert`；不返回 Cookie / Token 内容。 |
| POST | `/api/stock-watch/check` | query `id?`（`swap` / `drive` 等目标 id） | `StockWatchState`（直接返回） | 200；检查进行中 → 409 `{ ok: false, error: "库存检查进行中" }`；异常 → 500 `{ ok: false, error }`。 |
| PUT | `/api/stock-watch/auth` | body（≤524,288 字节）：`{ cookie?: string, token?: string }` | `{ ok: true, state: StockWatchState }` | 200；超出上限 → 413 `{ ok: false, error: "请求体过大" }`；其他错误 → 400 `{ ok: false, error }`；写入 `NIO_STOCK_WATCH_COOKIE` / `NIO_STOCK_WATCH_TOKEN`。 |
| PUT | `/api/stock-watch/poll-sec` | body（≤524,288 字节）：`{ pollSec }`；`normalizeStockWatchPollSec` 取 `parseInt` 后最小 60，非法回退 300 | `{ ok: true, pollSec, state: StockWatchState }` | 200；413 `请求体过大`；400 `{ ok: false, error }`；成功后重排库存调度。 |
| POST | `/api/stock-watch/ack-alert` | body 可选 `{ id?: string }`（非法 / 空体忽略，视为全部确认） | `StockWatchState`（直接返回） | 200；将匹配项（或全部项）`alert` 置 `false` 并写回。 |
| GET | `/api/vehicle-photos` | — | `{ ok: true, photos: { side, front45, rear45, front, rear } }`，每项为文件 `Math.round(mtimeMs)` 或 `null` | 200；`Cache-Control: no-store`。 |
| GET / PUT / DELETE | `/api/vehicle-photos/{angle}` | path `angle` 先按 `[a-z0-9]+` 匹配，合法值仅 `side`、`front45`、`rear45`、`front`、`rear`（匹配正则但不在五值内 → 404 `unknown_angle`；含大写 / 连字符等不匹配正则的路径落入 `/api/{path}` 兜底）；PUT 原始图片字节（PNG / JPG / WebP，按魔数识别，≤12,582,912 字节） | GET 成功：图片字节（`image/png`、`image/jpeg`、`image/webp`），`no-store`；PUT / DELETE：`{ ok: true, photos }`（同一 map） | 匹配正则但非合法 angle → 404 `{ ok: false, error: "unknown_angle" }`；GET 无图 → 404 `not_found`；PUT 非图片 → 400 `{ ok: false, error: "只支持 PNG / JPG / WebP" }`；超限 → 413 `{ ok: false, error: "图片超过 12 MB" }`；其他方法 405 `method_not_allowed`；DELETE 不存在也返回 200；文件存放在 `dataDir/vehicle-photos/<angle>.<ext>`，旧扩展名文件被替换。`?v=` / `?_=` 仅供前端缓存控制，`?vehicle=` 供 Docker 绑定校验（§4）。 |
| GET | `/api/auth-slots` | — | `{ ok: true, slots: AuthSlot[] }`；`AuthSlot = { id, label, method, address, needsUrl, ok, kind, at }` | 200；固定顺序 `widget`、`status`、`journey`、`daily`、`change`、`checkin`（`src/lib/auth-slots.ts` 的 `AUTH_SLOTS`）；`ok` / `kind` / `at` 来自 `auth-slots.json`，无记录为 `null`。 |
| POST | `/api/quick-auth` | body（≤1,048,576 字节）：`{ text?: string, slot?: string, url?: string, token?: string }`；`text` 优先走 HAR/URL/Token 解析（`applyQuickAuth`），否则走 `applySlotAuth` | `{ ok: true, result: QuickAuthResult, runs: { vehicle: string, change: string } }`；`QuickAuthResult = { ok, tokenUpdated, updated: string[], power: string \| null, warnings: string[] }` | 200；JSON / 超限错误 → 400 `{ ok: false, error: "请求格式不对" }`；`text` 空白且无 `slot` → 400 `{ ok: false, error: "请先选中失效的接口，再填写地址和 Bearer Token" }`；`result.ok === false` → 400 `{ ok: false, error: warnings.join("；") \|\| "没有可用的内容", result }`；成功会追加日志、依次触发 vehicle / change 拉取并返回每个 slot 的 `"ok"` 或错误文本；GET → 404。 |
| GET | `/api/geocode/reverse` | query `lat`、`lng`（`Number(...)` 解析；缺省 `Number(null)` 为 0，源码不强制必填；非有限数无效） | `{ ok: true, provider: "amap" \| "osm", address: string }` | 200；非有限数 → 400 `{ ok: false, error: "invalid_lat_lng" }`；配置了 `NIO_AMAP_WEB_SERVICE_KEY` 时向高德查询，否则向 OpenStreetMap 查询；地图上没有这里的地名 → 404 `{ ok: false, error: "no_name", message }`；上游失败 / 无法连接 → 502 `{ ok: false, error: "amap_geocode_failed" \| "osm_geocode_failed", message }`。`message` 为可直接显示的原因。 |
| GET / PUT | `/api/card-layout` | PUT body（≤65,536 字节）：任意 JSON 对象（非数组） | GET：布局对象（缺文件 / 空文件 → `{}`）；PUT：`{ ok: true }` | GET 200，解析异常 500 `{ ok: false, error }`；PUT 200，非对象 / 数组 → 400 `{ ok: false, error: "invalid_body" }`，超限 → 413 `{ ok: false, error: "请求体过大" }`，其他异常 500；其他方法 405 / 404 按兜底。文件位于 `path.join(path.dirname(dataDir), "card-layout.json")`。 |
| GET | `/api/config`、`/config` | — | `{ ok: true, path, vehicle, change, general, map }` | 200；四段分别来自 `env-file.ts` 的 `VEHICLE_ENV_KEYS`（31 键）、`CHANGE_ENV_KEYS`（8 键）、`GENERAL_ENV_KEYS`（3 键）、`MAP_ENV_KEYS`（1 键），全部字符串；敏感键（`/_(TOKEN\|URL\|KEY\|CODE\|BODY\|MOBILEINFO\|WEBHOOK\|BLACKBOX)$/` 且非空）遮罩为 `'••••••••'`（`MASKED_CONFIG_VALUE`）；读取异常 500 `{ ok: false, error }`；该分支未命中 / 非 GET 时返回 404 `not_found`。 |
| PUT | `/api/config/{section}`、`/config/{section}` | `{section}` 仅 `vehicle`、`change`、`tray`、`map`、`mqtt`、`alerts`（`scripts/env-config-api.ts` 以字面量匹配 `/config/vehicle`、`/config/change`、`/config/tray`、`/config/map`）；body（≤262,144 字节）为该段字符串键值对象；等于遮罩占位值 `'••••••••'` 的键视为未修改 | `{ ok: true, updated: string[] }`；全为未修改的遮罩值时 `updated: []` | 200；无更新且无遮罩占位 → 400 `{ ok: false, error: "没有可更新的字段" }`；超限 → 413 `{ ok: false, error: "请求体过大" }`；其他异常 → 500 `{ ok: false, error }`；成功后写 `config.env`、重载 env；`/config/vehicle` 额外重排车辆 / 签到 / 福利调度（Docker 下 `NIO_APP_MODE === "docker"` 不立即拉取），`/config/change` 重排换电调度，并通知数据更新。该分支下未支持的方法 / 子路径（如 `PUT /config`、`GET /config/vehicle`）返回 404 `not_found`，不是 405。 |
| POST | `/trigger`、`/api/fetch-now` | — | `{ ok: true, target: "all", at }` | 200；依次触发 vehicle 与 change 拉取并 `notify()`；失败 500 `{ ok: false, target: "all", error }`。 |
| POST | `/trigger/vehicle`、`/api/fetch-vehicle` | — | `{ ok: true, target: "vehicle", at }` | 200；失败 500 `{ ok: false, target: "vehicle", error }`。 |
| POST | `/trigger/change`、`/api/fetch-change` | — | `{ ok: true, target: "change", at }` | 200；失败 500 `{ ok: false, target: "change", error }`。 |
| POST | `/trigger/checkin`、`/api/fetch-checkin` | header `X-NIO-Checkin: submit`（可选；存在时 `runCheckinForce(true)`，否则仅检查） | `{ ok: true, target: "checkin", at }` | 200；失败 500 `{ ok: false, target: "checkin", error }`；GET 这些 `/api/fetch-*` 会落入未知 `/api/*` → 404，`GET /trigger*` 落入静态 SPA 兜底。 |

**备份白名单（18 个文件）**：`vehicle.json`、`history.json`、`last-fetch.json`、`change.json`、`last-fetch-change.json`、`change-ledger.json`、`change-ledger-state.json`、`checkin.json`、`checkin-history.json`、`last-fetch-checkin.json`、`welfare.json`、`daily.json`、`daily-history.json`、`journey.json`、`journey-history.json`、`power.json`、`card-layout.json`、`fetch-log.json`。恢复时按该列表过滤，不认识的键静默跳过。

## 4. Docker session 路由表（`apps/session/server.ts`）

全局守卫与响应头见 §2.2 / §2.3。`reply(code, body = {})` 的默认 body 是 `{}`，所以下文的 `{}` 即空 JSON 对象。注意：session 路由中的 `/api/session`、`/api/{login,renew,verify,select,cancel,logout}` 以及 `/screen` 在源码里直接比较完整 `req.url`，带查询串（如 `/api/session?_=1`）不匹配这些分支（`/api/session` 会落入 404 `{}`，写路由会落入 403 / 409 / 404）；`/health`、静态路径与代理分支使用 `pathname`，允许查询串。

| 方法 | 路径 | 请求 / 约束 | 响应 | 状态码与要点 |
|---|---|---|---|---|
| GET | `/health` | 先过 `localRequest`；在密码门之前处理 | `{ ok: true }` | 200；非 GET → 405 `{}`。Compose healthcheck 使用 `GET /health`（不带 Cookie）。 |
| GET | `/auth/login` | 启用 `NIO_WEB_PASSWORD` 且未通过 `mayAccess` 时，作为普通非 `/api/` 页面渲染登录表单 | HTML 登录页（`loginPage()`） | 200（仅未通过密码门时）；启用密码且已登录、或未启用密码时落入静态查询 → 404 `{}`。 |
| GET / POST | `/auth/create` | 仅在没有账户时；本机，或没有任何记录时的局域网（来源和 `Host` 都是私有地址，没有反向代理的请求头）；POST 必须带同源 `Origin`，表单 `name`、`password`（至少 8 位）、`again` | HTML；POST 成功后 303 + `Set-Cookie: dash_auth=...` + `Location: /` | 200 / 303；内容不对 400，不允许创建 403，都是 HTML。已有账户时 GET 为 303 到 `/`。 |
| GET | `/auth/later` | 仅在没有账户时，仅本机 | 303 + `Set-Cookie: nio_later=1` | 以后打开首页不再先显示创建页。 |
| POST | `/auth/login` | `NIO_WEB_PASSWORD` 必须非空；限流 10 次 / 10 分钟 / 来源（见 §登录限流）；body ≤4,096 字节；`Content-Type` 含 `application/json` 时取 `{password}`，否则按表单 `password` 解析 | 成功：303 空 body + `Set-Cookie: dash_auth=...` + `Location: /`；失败：HTML 登录页 | 303 成功；401（密码错误，HTML，累计失败）；429（超限，HTML + `Retry-After` 秒数）；`readRequestBody` 错误 / 解析异常 → 400 `{}`（超限会销毁连接）；`localRequest`（Host / 不匹配的 Origin / `sec-fetch-site`）失败 → 403 `{}`。启用密码时允许请求不带 Origin。未启用 `NIO_WEB_PASSWORD` 时该分支不生效，请求落入统一写守卫（缺少同源 Origin 或 `X-Dash: 1` → 403 `{}`，否则 404 `{}`）。 |
| GET | `/api/session` | 无 `X-Vehicle` 要求；启用密码时需 `dash_auth` | `publicState(req)`（见下） | 200；启用密码且 `mayAccess` 失败 → 401 `{ error: "unauthorized" }`。 |
| POST | `/api/login` | 必须 `POST` + `Origin` 同源 + `X-Dash: 1`；`phase === "idle" && !workspace.busy`；可在无 account 时调用（用于重新登录） | `publicState(req)` | 202；同时设置 `dash_view` Cookie 并启动 `run('login')`；403（守卫不满足）；409 `{}`（忙 / 非 idle）。 |
| POST | `/api/login/native` | 写守卫同 `/api/logout`；body `{ brand, mode, mobile, countryCode, code?, password?, account? }`，`account` 是要重新登录的账号（`accounts[].key`），不写就是添加账号 | `publicState(req)` | 202，结果看之后的 `/api/session`：登录得到的账号不是 `account` 时不保存，`notice` 写明原因，见 [ADR 0047](../adr/0047-one-page-of-accounts.md)。body 不是 JSON → 400，正在忙 → 409。 |
| POST | `/api/renew` | 同上守卫；要求 `account` 存在 | `publicState(req)` | 202；启动 `run('renew')`；无 account → 404 `{}`；403 / 409 同上。 |
| POST | `/api/verify` | 同上守卫；要求 `account` 存在 | `publicState(req)` | 202；启动 `run('verify')`；无 account → 404 `{}`；403 / 409 同上。 |
| POST | `/api/select` | 同上守卫；要求有 account，登录已失效的车也能选；`X-Vehicle` 必须匹配 `login.cars` 中某辆车的 `vehicleKey(login, car.id)` | `publicState(req)` | 202；启动 `run('verify', selected.id)`；不匹配 / 无 account → 404 `{}`；403 / 409 同上。 |
| POST | `/api/cancel` | 必须 `POST` + `Origin` 同源 + `X-Dash: 1`；`mayView(req)`（`dash_view` Cookie = 当前 `owner`）且存在可取消的 worker（`cancel`） | `{}` | 202；取消当前登录 / 续期 worker；条件不满足时继续走后续门（忙 → 409 `{}`，否则 404 `{}`）。`/api/cancel` 不受 `phase` / `workspace.busy` 阻塞。 |
| POST | `/api/account-name` | 同上守卫；`X-Account` 指明账号；body `{ name }`，最多 20 字，空字符串恢复为品牌 | `publicState(req)` | 202；没有这个账号 → 404 `{}`。`/api/renew`、`/api/verify`、`/api/logout` 也接受 `X-Account`，没有时为当前车辆所属的账号；`/api/logout` 只作用在这一个账号上。 |
| PUT | `/api/owner` | 仅主人本人；同源 `Origin`；body `{ name, password?, current? }`，改密码时 `current` 是现在的密码 | `{ ok: true }` + 新的 `Set-Cookie: dash_auth=...` | 200；内容不对或当前密码不正确 400，家庭成员 403，尝试过多 429。改密码后其他设备的凭据失效。 |
| GET | `/api/earlier-accounts` | 仅主人本人，没有登录车企账号时也能用 | `{ ok: true, accounts }`，每项 `{ key, brands, cars, checkins, orders, shared, showable }`，`cars` 为 `{ key, name, model, brand, left, elsewhere, trips, firstAt, lastAt }` | 200；家庭成员 403。有记录、不在账号列表里的账号，见 [ADR 0044](../adr/0044-earlier-accounts.md)。`shared` 表示同一个人还有别的品牌的账号在列表里；`elsewhere` 的车现在在另一个账号里，这里是以前分开存的旧记录；别的账号正在用的记录不列出，也不会删除，见 [ADR 0046](../adr/0046-records-follow-the-car.md)。 |
| POST / DELETE | `/api/earlier-accounts/{key}` | 同上；同源 `Origin`；POST 的 body `{ brand? }`，`brands` 为空时必须写明 | 同上，剩下的账号 | 200。POST 把账号放回列表，标 `unbound: true`；DELETE 删除它的全部记录，不能恢复。没有这个账号 → 404，正在更新车辆 → 409，没有写品牌 → 400，还有任务在读取这个账号或没有删完 → 500 `{ ok: false, error }`，都可以重试。 |
| GET / POST | `/api/visitors` | 仅管理员；POST 要求同源 `Origin`，body `{ name, level, cars, accounts, password }`，`level` 为 `status` / `all` / `operate` / `admin` | `{ ok: true, visitors, cars, accounts, owner: { name, mine } }`：家庭成员（不含密码），以及可以勾选的车和账号 | 200；内容不对、密码重复或没有创建账户 → 400 `{ ok: false, error }`；10 分钟内设密码超过 10 次 → 429。 |
| PUT / DELETE | `/api/visitors/{id}` | 同上；PUT 的 `password` 为空表示不改 | 同上 | 200；改密码或删除后，这位访客的凭据立即失效。 |
| PUT | `/api/companion` | 要求同源 `Origin`；`X-Vehicle` 指明一位老伙伴；body `{ name?, hidden?, leftOut? }`，名字最多 20 字，空字符串恢复为蔚来的名字，`leftOut` 为 `true` 时不计入各车合计 | `{ ok: true }` | 200；还在账号里的车 → 404，名字太长 → 400。老伙伴是已不在账号里、还有记录的车，由 `/api/session` 的 `session.companions` 列出，最后有记录的在前：`{ id, key, name, model, image, brand, hidden, firstAt, lastAt }`，`id` 与订单的 `vehicleId` 相同。它们不在 `vehicles` 里，不能用 `/api/select` 选中；页面用 `X-Vehicle` 指明，只能读取以前的记录，其他请求返回 403（`/data/` 下的文件 404），见 [ADR 0039](../adr/0039-old-companions.md)。 |
| POST | `/auth/logout` | 启用密码且已登录 | 空 | 204，清除 `dash_auth`；凭据本身不作废。 |
| POST | `/api/logout` | 同上守卫；body 可省略，`{ forget: true }` 表示从列表移除 | `publicState(req)` | 202。默认解除绑定：清掉登录凭据，账号和车留在 `accounts`、`vehicles` 里，标 `unbound: true`（同时 `result: "reauth"`、`expired: true`），记录照常查看；`forget` 时从列表移除，记录不删。没有这个账号 → 404；写盘失败 → 500 `{}`；403 / 409 同上。已解除绑定的账号请求 `/api/renew`、`/api/verify` 或要问蔚来的接口 → 401。 |
| GET（Upgrade） | `/screen` WebSocket | 仅 `req.url === "/screen"`（无 query）；`localRequest(req)`；`Origin` 存在且 `sameOrigin(req)`；`phase === "login"`；`mayView(req)`；当前无其他 viewer | WebSocket 二进制流（noVNC） | 条件满足时与 `127.0.0.1:5900`（x11vnc）做原始 TCP splice，转发 `sec-websocket-key` / `sec-websocket-version` / `sec-websocket-protocol`；同一时间仅一个 viewer；任一条件不满足直接 `socket.destroy()`（无 HTTP 状态）。普通 HTTP `GET /screen` → 404 `{}`。 |
| GET | 静态资源：`/`、`/tokens.css`、`/style.css`、`/garage.js`、`/garage.css`、`/nav.js`、`/app.js`、`/rfb.js`、`/road.svg`、`/road-onvo.svg`、`/road-firefly.svg`、`/skins.css`、`/skin.js`、`/icon.svg`、`/apple-touch-icon.png`、`/manifest.webmanifest`（`application/manifest+json`）、`/cars/*.webp`、`/modules/*`（js / css / png / webp / html） | 启用密码且无 `dash_auth` 时除 `GET /health` 等外的非 `/api/` GET 返回登录页 200（不返回静态文件）；未启用密码或已登录时按 `web/` 目录读取 | 文件字节（MIME 来自 `files` map / `moduleTypes`） | 200；`/modules/index.html` 使用专用 CSP（§2.2）；`image/*` 的 `Cache-Control` 被覆盖为 `private, max-age=86400`；未知路径 → 404 `{}`；静态只处理 GET（写方法落到统一写守卫，见下）。 |
| GET（session 写路由） | `/api/login`、`/api/renew`、`/api/verify`、`/api/select`、`/api/cancel`、`/api/logout` | 这 7 个路径在 `sessionRoutes` 集合内；GET 不进入代理分支 | — | 404 `{}`（非 GET 的写路由且方法不是 POST 时进入统一写守卫，返回 403 `{}`）。 |
| GET / 非 GET | `/api/{path}`（除 `sessionRoutes` 外的所有 `/api/*`） | 启用密码时先过 `dash_auth`（否则 401 `{ error: "unauthorized" }`）；account 必须存在（否则 401 `{}`）；登录已失效（`reauth`）时照常回答本机的记录，只有要问蔚来的 `/api/fetch-*`、`/api/welfare/refresh`、`/api/station-live` 返回 401 `{ ok: false, error }`（见 [ADR 0041](../adr/0041-records-without-login.md)）；非 GET 必须同源 `Origin` + `phase === "idle"`；必须 `X-Vehicle` 匹配当前 `vehicleKey`（参见 §2.5） | 由 `Workspace` 转给 `createAppServices`，响应形状与 §3 相同 | 代理分支：非 GET 非同源 → 403 `{}`；phase 非 idle → 409 `{ error: "正在更新车辆，请稍后重试" }`；`X-Vehicle` 不匹配 → 409 `{ error: "当前车辆已切换，请刷新页面" }`；`createAppServices` 未激活（无登录）或 `/data/` 非白名单 → 404 空响应（`res.writeHead(404).end()`，无 JSON）；其余状态码同 §3。唯一 X-Vehicle 例外：`GET /api/vehicle-photos/{angle}` 且 query `vehicle=<当前 key>`。 |
| GET / 非 GET | `/data/{path}` | 启用密码时先过 `dash_auth`；account 必须存在（否则 401 `{}`），登录已失效时照常返回；非 GET 同源 `Origin` + `phase === "idle"`；必须 `X-Vehicle` 匹配（无照片例外） | 白名单文件响应（同 §3 `/data/*`） | 白名单仅 15 个：`/data/vehicle.json`、`/data/history.json`、`/data/change.json`、`/data/checkin.json`、`/data/checkin-history.json`、`/data/last-fetch.json`、`/data/last-fetch-change.json`、`/data/last-fetch-checkin.json`、`/data/welfare.json`、`/data/daily.json`、`/data/journey.json`、`/data/daily-history.json`、`/data/journey-history.json`、`/data/power.json`、`/data/stock-watch.json`。不在白名单 → 404 空响应；其余 403 / 409 同代理分支；写出方法在 app-server handler 内也无写操作（文件服务）。 |

**`publicState(req)` 形状**（`GET /api/session` 与登录 / 续期 / 验证 / 选择 / 退出写路由的 202 响应）：

```json
{
  "phase": "idle | opening | login | renewing | verifying",
  "notice": "",
  "ownLogin": false,
  "session": null
}
```

- `phase` 初值 `idle`；`ownLogin = Boolean(mayView(req))`。
- `loginBrand`：登录页默认的品牌（`NIO_BRAND`）。
- `accounts`：每个登录 `{ key, title, name, brand, result, expiresAt, checkedAt, nextAt, cars, ordered, tasks }`；`title` 为名字或品牌，`tasks` 为「自动任务」里有没有它的内容（现在三个品牌都有，v2.14.0 及以前萤火虫没有），`cars` 为车辆数，`ordered` 为已下单未提车的车名。
- `session` 为 `null`（未登录）或：
  - `expiresAt`（number | null）、`checkedAt`（number | null）、`rotatedAt`（number | null）、`extendedAt`（number | null）、`nextAt`（number）、`result`（`initial | rotated | extended | unchanged | retry | reauth`）。
  - `verification`：`{ status: "ok" | "denied" | "error" | "no-cars" | "unavailable", cars?: number, stale?: boolean, source?: "widget" | "status", at: number, reading?: VehicleReading }`；`VehicleReading` 来自 `apps/session/account.ts#readVehicle`，包含 `sampledAt`、`soc`、`range`、`actualRange`、`charge`、`power`、`mileage`、`state`、`inside`、`outside`、`climate`、`locked`、`trunkClosed`、`hoodClosed`、`doorsClosed`（4 项布尔 / null）、`windows`（4 项数字 / null）、`pressures`（4 项数字 / null）、`warnings`（车机上正在显示的报警文字，没有时为空数组）。
  - `account`（当前车辆所属账号的 key）、`brand`、`nioAccount`（签到和福利所用的蔚来账号 key，没有为 `null`）。
  - `restored`（boolean）、`workspaceKey`（当前车辆 key）、`vehicles`（所有账号的车：`{ key, id, name, model?, image?, selected, paused?, expired?, account, brand }[]`；`expired` 表示它的登录已失效，只能查看记录，这时 `paused` 也为 `true`）、`alerts`（`stock-watch.json` 中 `alert === true` 的项，映射为 `{ id, name, label, at }`）。

## 5. 状态码与信封对照

| 状态码 | app-server | apps/session |
|---|---|---|
| 200 / 201 / 202 | 200 常规成功；201 创建围栏；POST 无 202 | 200 查询 / 静态 / 登录页；202 登录流程受理（`publicState` 或 cancel 的 `{}`）。 |
| 303 | — | `/auth/login` 成功重定向 `/` 并种 `dash_auth`。 |
| 400 | 参数 / JSON / 编码校验失败；`{ ok: false, error }`（具体中文或固定 token） | 登录请求体读取 / 解析失败 → `{}`。 |
| 401 | — | `dash_auth` 缺失或错误（`/api/*` 为 `{ error: "unauthorized" }`）；无 account 的代理请求 → `{}`；登录已失效时要问蔚来的请求 → `{ ok: false, error }`；`/auth/login` 密码错误 → HTML 登录页。 |
| 403 | `startAppServer` Host / Origin 不匹配，静态路径越界；`{ ok: false, error: "forbidden" }` | `localRequest`（Host / Origin / `sec-fetch-site`）失败 → `{}`；session 写路由缺少同源 `Origin` 或 `X-Dash: 1` → `{}`；代理写入 `Origin` 不匹配 → `{}`。 |
| 404 | 未知 `/api/*`、能量会话 / 围栏 / 行程不存在、照片不存在 / 未知角度；`{ ok: false, error }`（`not_found` / `unknown_angle`） | 未知静态 / GET 写路由 → `{}`；无 account 的 renew / verify / select → `{}`；select 目标不匹配 → `{}`；未命中 `/api/*` 由代理内部返回 app-server 的 404（若有 account）或 401 `{}`（无 account）；`/data/` 非白名单 → 404 空响应。 |
| 405 | 方法不匹配（含 `/api/energy-*`、围栏、照片等）；`{ ok: false, error: "method_not_allowed" }` | 仅 `/health` 非 GET → 405 `{}`；session 写路由非 POST → 403 `{}`；静态非 GET 落入写守卫 → 403 / 409。 |
| 409 | 仅 `POST /api/stock-watch/check` 并发检查：`{ ok: false, error: "库存检查进行中" }` | 代理写入时 `phase !== "idle"` → `{ error: "正在更新车辆，请稍后重试" }`；`X-Vehicle` 不匹配 → `{ error: "当前车辆已切换，请刷新页面" }`；session 写路由 / cancel 兜底在 `phase` 或 `workspace.busy` 忙时 → `{}`。 |
| 413 | 库存 auth / poll-sec、配置写入、布局 PUT → `{ ok: false, error: "请求体过大" }`；照片 → `{ ok: false, error: "图片超过 12 MB" }` | —（登录 body 超限为连接销毁 + 400 `{}`）。 |
| 429 | — | `/auth/login` 限流：HTML 登录页 + `Retry-After`。 |
| 500 | 外层兜底 `internal_error`；路由自有 catch 可能返回具体 message / trigger 的 `{ ok: false, target, error }` | `/api/logout` 写盘失败 → `{}`；代理内部沿用 app-server 500；未捕获异常由 Node 服务器处理（框架未设置统一内部错误 JSON）。 |
| 502 | 仅 `/api/geocode/reverse` 上游失败：`{ ok: false, error: "amap_geocode_failed" \| "osm_geocode_failed", message }` | 代理内部沿用。 |

**无 SSE 决策**：契约不提供 `text/event-stream` 或 `EventSource`；需要实时性的页面继续轮询（例如 `/api/session`、`/api/fetch-log`、`/api/tray`）。WebSocket 仅 `/screen`，且只存在于 Docker 入口；其他入口不得新增 WebSocket 升级路径，除非走契约变更流程。

## 6. 路由族归属（D3 / D7 裁决）

D3（侧功能去留）与 D7（legacy `deploy/` 去留）的冻结结论如下；Phase 4 的 `nio-api` / `nio-mated` 按此实现，所有 HTTP 路由由 Rust 主服务提供，不再有辅助进程，公开 HTTP 路径与响应形状保持不变。

| 路由族 / 能力 | 路由示例 | Phase 4 归属 | 说明 |
|---|---|---|---|
| 健康检查 | `/health` | Rust 核心 | 两层入口均保留。 |
| 拉取日志 | `/api/fetch-log`、`/fetch-log` | Rust 核心 | 保留 `/fetch-log` 别名与日志快照形状。 |
| 存储文件 | `/api/storage-files` | Rust 核心 | 返回路径与文件状态。 |
| 签到历史读取 | `/api/checkin-history` | Rust 核心 | 仅读取。 |
| 托盘聚合 | `/api/tray` | Rust 核心 | 聚合读取数据快照；`display` 为 `NIO_TRAY_DISPLAY`，`orders` 为订单数，供 Mac 菜单栏标题使用。 |
| 提醒列表 | `/api/notifications`（GET） | Rust 核心 | `{ ok: true, items: [{ id, title, body, tag, at }] }`，最近 50 条，`id` 递增。不需要蔚来登录，但需要访问密码。连接到服务器的 Mac 版读取它来发系统通知。 |
| 连接服务器 | `/api/server-connection`（GET / PUT / DELETE） | 仅 Mac 版 | PUT `{ url, password }`；返回 `{ ok: true, url }`，`url` 为 `null` 表示使用本机数据。连接后本机服务停止读取蔚来，并把 `/api/*`、`/data/*` 转发给服务器；连不上时返回 502 和原因。见 [ADR 0016](../adr/0016-mac-client-mode.md)。 |
| 查找服务器 | `/api/server-connection/nearby`（GET） | 仅 Mac 版 | 返回 `{ ok: true, servers }`，`servers` 是局域网里 `/health` 有正确回答的地址，如 `http://192.168.1.10:17861`。见 [ADR 0036](../adr/0036-find-server.md)。 |
| 应用更新 | `/api/app-update`（GET / POST） | Rust 核心 | `{ ok: true, update: { current, app, dataMounted, checkedAt, latest, android } }`。`app` 为 `mac` 或 `docker`；`dataMounted` 为 `false` 时，容器没有挂载数据目录，删除容器会丢失记录；`latest` 为比当前新的 GitHub Release `{ version, publishedAt, notes, page, download }`，没有时为 `null`。`android` 为上次查到的安卓安装包 `{ version, urls, sha256 }`，不比较版本，`urls` 按先后次序试，还没查过时为 `null`；安卓应用用它更新自己。GET 只读上次的结果，POST 先向主页和 GitHub 查询，取较新的，两边都查不到时返回 502 和原因。不需要蔚来登录，但需要访问密码。Mac 版连接服务器后仍由本机回答。 |
| 自动备份 | `/api/auto-backup`（GET / POST） | Rust 核心 | GET 返回 `{ ok: true, backup: { app, own, hasPassword, folder, webdav, running, restoreError, restored, keep } }`，不含任何密码；`folder`、`webdav` 为 `{ on, doneAt, size, error, path \| url, user }`。POST 用 `action` 区分：`password`（设置备份密码）、`save`（检查并保存一个位置，随后备份一次）、`off`、`run`、`list`（返回 `[{ name, size, at, own }]`，新的在前）、`restore`。`run`、`restore` 立即返回，结果看 GET；恢复成功后服务自动重启，`restored` 为 `{ at, from }`。失败返回 400 和原因。不需要蔚来登录，但只有看板的主人能用，家庭成员一律返回 403 和原因。见 [ADR 0040](../adr/0040-auto-backup.md)。 |
| 统计 | `/api/analytics` | Rust 核心 | `AnalyticsSummary`。 |
| 行程 | `/api/drives`、`/api/drives/{id}` | Rust 核心 | 读 SQLite。 |
| 行程分类 | `/api/drives?limit=`、`PUT /api/drives/{id}/label`、`GET` / `PUT /api/drive-rules` | 仅 Rust 核心 | `/api/drives` 每项附加 `startPlace`、`endPlace`（围栏名）、`startAddress`、`endAddress`（地名，先用蔚来行程的，没有时用地图查到的）、`category`、`categorySource`（`manual` / `rule`）、`note`；`limit` 默认 200，最大 100000。`joined` 表示由几段合并而成。`PUT /api/drives/{id}/join` 与前一次合并，`DELETE` 拆开，都返回结果行程的 `id`；间隔超过 3 小时或中间有充电、换电时返回 400。标签请求体为 `{ category: string \| null, note: string \| null }`；`PUT /api/drives/labels` 一次设置多条，请求体为 `{ ids: string[], category: string \| null }`，备注不变，返回 `saved` 条数，规则请求体为 `{ rules }`，整体替换。见 [sqlite.md](sqlite.md) §4.14.2。 |
| 统计总览 | `/api/statistics`（GET） | 仅 Rust 核心 | 当前车辆按上海时区自然月汇总：`{ ok: true, statistics: { recordedSince, chargesSince, months, days, bills, maintenance, fixedCosts, fuelPrice, assistedDriving, checks, orderCheck } }`。`recordedSince` 为本应用第一次读到这辆车的日期；`chargesSince` 为从哪天起知道每次充电（包括推算的），更早的行程还没读完时会往后移。`months` 含充电 / 换电次数、电量与费用、`swapSaved`（换电用权益、优惠券和补贴抵掉的钱，与「换电档案」的省下相同，`days` 也有）、`chargeEstimatedCount`（`chargeCount` 里按蔚来的行程推算的次数，`days` 也有）、行程次数 / 里程 / 时长 / 电耗、里程表首末读数，行程包括蔚来记录的以前的行程；`driveMeasuredKm` 为 `driveEnergyKwh` 对应的里程，`driveUnlistedKm` 为只有每天里程、没有单次行程的部分，`accelerations`、`brakings`、`turns` 为蔚来记下的急加速、急减速和急转弯次数，`habitKm` 为有这些记录的里程；`usedKwh` / `usedKm` 为全部耗电（含停车）和同期里程，按每次行程前后的电量算，行程没有读完的月份用蔚来的月报。这几项和 `parkingCost` 在 `days` 里也有，但按月付的停车费只在 `months` 里；`days` 只列出有行程、补能或停车费的日期，`driveDistancesKm` 为当天每次行程的里程；`bills` 逐条列出充电和换电的日期、类型、地点与费用，`estimated` 为 `true` 的是推算的充电，`place` / `cost` 为 `null` 表示未记录（与 ¥0 不同）；`fixedCosts` 与固定支出接口相同，按填写的原样返回，由页面按天分摊；`fuelPrice` 为 95 号油价 `{ province, provinces, prices: [{ from, price }] }`，`province` 认不出来时为 `null`，`prices` 只有这个省份的，旧的在前；`assistedDriving` 为蔚来统计的辅助驾驶用量，没读到时为 `null`：`total`（提车至今）和 `months`（按月）含里程 `km`、`highwayKm`、`cityKm`、`unsplitKm`（没有区分高速和城区的 NOP+）、同期总里程 `drivenKm`，以及 `zeroTouch`、`zeroBrake`、`parkings`、`oneGo` 次数，`days` 为用过的日子的 `[公里, 秒]`，`streak` / `bestStreak` 为连续打卡天数，`milestones` 为 `[{ kind, progress, levels: [{ value, reached, percent }] }]`。`checks` 为过完的月份和蔚来的月报比（见 [ADR 0050](../adr/0050-reconcile.md)），旧的在前，以前的记录第一次全部读完以后才有：`[{ month, km, swaps, charge, charged, differences }]`，前三项为 `{ here, nio }`，没有可比的为 `null`，`charge` 的单位是 kWh；`charged` 为这里不知道充电的月份里蔚来记的度数；`differences` 为相差较多的项 `[{ of, why }]`，`of` 是 `km`、`swaps` 或 `charge`，`why` 是查到的原因，查不出时为空：`across`（行程、换电或充电在月底，两边算在不同的月份）、`gap`（`from`、`to`、`km`：里程表在两段行程之间多走了，蔚来的行程列表里没有）、`unordered`（`at`、`kwh`：电量增加得只有换电才有那么快，但没有订单）、`alone`（`count`：没有订单的换电）、`uncounted`（`here`、`nio`：按电量变化算出的充电次数比蔚来记的多）、`parked`（`days`：充电前后停了几天）、`since`（`day`：从这天起才知道充电）。`orderCheck` 为订单和花费比 `{ orders, paid, missing, changed, changedBy, unsettled, charges, chargesPaid }`：换电订单数、实付合计、没有记上的订单的下单时间、车主改过花费的次数和一共多多少、还没读到实付的订单数，以及付过钱的充电订单数和实付合计；一笔订单都没有时为 `null`。加 `?vehicles=all` 时改为返回账号下每辆车：`{ ok: true, vehicles: [{ name, model, selected, statistics }] }`，已不在账号里的车（老伙伴）用保存下来的名字，`name` 为 `null` 表示不知道名字；它的固定支出算到最后一条记录那天为止。该路由不进入 OpenAPI。 |
| 电池 | `/api/battery`（GET） | 仅 Rust 核心 | `{ ok: true, battery: { days, dwellMinutes, swappedAt, capacity, standing } }`。`days` 为每天的满电标准续航（电量 ≥30% 时按比例折算的中位数）与里程；`dwellMinutes` 为 10 档电量各停留的分钟数，超过 6 小时没有采样的间隔不计。`swappedAt` 为最近一次换电的时间，没有为 `null`；`capacity` 只含现在这块电池，每月一条 `{ month, kwh, km }`：满电能存的度数（电量 ≥50% 的行程读数的中位数，不到 10 个读数的月份不列）和到当月底用它开过的里程；`standing` 按停车开始的月份列出 `{ month, stays, hours, lostSoc }`，只算停 6 小时以上、期间没有充电和换电的停车，`lostSoc` 为一共少掉的百分点。 |
| 行程电耗 | `/api/trip-energy`（GET） | 仅 Rust 核心 | `{ ok: true, energy: { trips, updates, nop } }`，数据来自蔚来的行程记录。`trips` 新的在前：`{ startAt, endAt, distanceKm, kwh, driving, recovered, accelerations, brakings, turns, speeds }`，`driving` 为行驶用电占整段的百分比，`recovered` 为回收的电占行驶耗电的百分比，`speeds` 以每档车速的下限为键（每档 20 km/h，最高 120），值为 `{ km, kwh }`；`climb` 为 `{ up, down, lowest, highest }`（米），还没算出或算不出时没有这一项；`maxSpeed` 为最高车速（km/h）；`assisted` 为蔚来统计的辅助驾驶 `{ assistedKm, assistedSeconds, nopKm, nopHighwayKm, nopCityKm, nopSeconds, zeroTouch, zeroHardBrake }`，`assistedKm` 包含 NOP，蔚来没有给的项为 `null`，全都没有时没有这一项；只列出近 90 天和每次升级前后 30 天里 5 km 以上的，其余行程见下一行。`updates` 为每个版本装上的时间 `{ version, name, at }`，新的在前。`nop` 比较同一段路上用 NOP+ 和自己开的电耗，用到全部行程：`{ km, trips, change, margin }`，`change` 为百分之几（低于 0 是 NOP+ 更省），差别不够清楚时为 `null`，`margin` 为误差（百分点）；能比的路不够长时 `nop` 为 `null`，算法见 ADR 0038。 |
| 以前的行程 | `/api/earlier-drives`（GET） | 仅 Rust 核心 | `{ ok: true, drives }`，新的在前：`{ id, startAt, endAt, distanceKm, durationMin, energyKwh, startMileage, endMileage, startLat, startLng, endLat, endLng, maxSpeedKmh, outsideTempAvg, startAddress, endAddress, startPlace, endPlace, category, categorySource, measured, fromNio: true, legs }`。来自蔚来的行程列表，只有本应用没有记录到的：同一时间有自己的行程，或前后两段自己的行程里程表相连时不列出。`energyKwh`、`startSoc`、`endSoc` 和 `measured`（同 `/api/drives/{id}`，`speeds` 为空）只有打开过的行程才有，其余为 `null`；坐标和地址同样要等路线读到；`outsideTempAvg` 是当地天气的气温（见 external-apis.md 3.7.8），不是车上的读数。`startPlace` / `endPlace` 为围栏名，`category` 按分类规则得出，不能手动修改。在蔚来 APP 里合并过的行程才有 `legs`，旧的在前：`{ startAt, endAt, distanceKm, durationMin, energyKwh, startMileage, endMileage, startLat, startLng, endLat, endLng, startAddress, endAddress, startPlace, endPlace }`，只含本应用没有记录到的几段，同时有 `legsFrom`：`originals` 表示时间、里程和地名取自蔚来的原旅程，只有耗电是分摊的；`stops` 表示按中途停车拆开，里程也是分摊的，中途的地名要在「地点与足迹」查过才有；这时上面的 `distanceKm`、`durationMin`、`energyKwh` 是这几段的合计，`outsideTempAvg` 为 `null`，少了几段时 `measured` 和 `endMileage` 也为 `null`（见 ADR 0045）。轨迹用 `/api/drives/{id}` 读（`id` 以 `nio-` 开头），返回 `{ ok: true, positions }`，每个点有时间和坐标，读到之后还有 `speed`、`power`、`height`、`assist`（同上面 `/api/drives/{id}` 的 `track`）。 |
| 导入进度 | `/api/import-progress`（GET） | 仅 Rust 核心 | 首次使用时从蔚来读回以前的记录还剩多少，账号下所有没有暂停记录的车一起算：`{ ok: true, progress: { orders, months, lists, tripsRead, trips, secondsLeft, keepOpen } }`，全部读完过一次以后为 `null`。`orders` 为还没读的换电和维保，`months` 为还没读每日里程的月份，`lists` 为还没列出行程的月份，`secondsLeft` 在行程总数还不知道时为 `null`，`keepOpen` 表示由 Mac 版自己读取、退出后会停。 |
| 地点 | `/api/places`（GET） | 仅 Rust 核心 | `{ ok: true, history: { places, routes } }`。`name` 为围栏名，`address` 为后台查询到的地名。停留按围栏归类，围栏外 200 米内算同一地点；`arrivals` 为北京时间每小时到达次数，`idleSoc` 为停放期间掉的电量百分点（不含充电）；`idleMinutes` 为对应的停放时间，以前的停留只算 6 小时以上、前后没有充换电的；包括由蔚来的行程得出的以前的停留，`unmapped` 为还没有读到路线的行程数；`routes` 的 `from` / `to` 是 `places` 的下标。 |
| 温度和电量 | `/api/temperatures`（GET） | 仅 Rust 核心 | `{ ok: true, temperatures: { samples, days, recordedSince } }`，旧的在前。`samples` 为最近 7 天的每次采样 `{ at, outside, inside, soc }`；`days` 为每个有记录的日期 `{ day, outside, inside, soc }`，各含 `low`、`high` 和按时间加权的 `mean`，没有读数时为 `null`；没有车辆采样的日子没有 `inside`：`outside` 来自以前行程的当地天气，`soc` 按每次行程前后的电量推算，不含充电的过程。`recordedSince` 为第一个有车辆采样的日期。 |
| 胎压 | `/api/tyres`（GET） | 仅 Rust 核心 | `{ ok: true, tyres: { samples, days } }`，旧的在前。`samples` 为最近 7 天的每次采样 `{ at, press, temp }`，`press`（bar）和 `temp`（°C）各为四个轮胎的数组（左前、右前、左后、右后），没有读数的为 `null`；`days` 为每个有记录的日期 `{ day, press, temp }`，每个轮胎含 `low`、`high` 和按时间加权的 `mean`，没有读数时为 `null`。 |
| 轨迹地图 | `/api/tracks`（GET） | 仅 Rust 核心 | `{ ok: true, map: { tracks, stops } }`，新的在前。`tracks` 为每次行程的 `startAt`、`distanceKm` 和 `points`（`[纬度, 经度]`，WGS-84，精确到约 1 米）；`stops` 为每次充电和换电，没有坐标时 `lat` / `lng` 为 `null`。 |
| 换电档案 | `/api/swap-archive`（GET / PUT） | 仅 Rust 核心 | `{ ok: true, archive: { swaps, stations, days, odometerKm, chargePrice, perk } }`。`swaps` 旧的在前：`{ startAt, station, cost, saved, coveredBy, benefit, energyKwh, energySource, reading }`。`energyKwh` 和 `energySource` 同补能会话，`reading` 为空时也可能有订单电量。`cost` 为实付，`saved` 为原价里没有付钱的部分，没有时为 `null`；`coveredBy` 为抵扣用的权益、优惠券或加电补贴，用了异地加电时为 `null`；`benefit` 为 `true` 表示抵扣用的是车主权益；`reading` 为换下和换上的电池 `{ before: { soc, kwh }, after: { soc, kwh }, odometerKm, arrival: { km, kwh } }`（`arrival` 为开到换电站的那段行程），还没读到或蔚来已经没有时为 `null`；`days` 为每天的里程和耗电 `{ km, kwh }`（算法同统计总览的 `usedKwh`），以日期为键；`chargePrice` 为设置了电价的地方每度多少钱，没有时为 `null`；`stations` 去得多的在前：`{ name, count, cost, firstAt, lastAt, lat, lng, source, searched }`，同一座站的不同写法合并，坐标为 WGS-84，`source` 为 `manual`（车主标的）、`nio`（蔚来充电地图）、`recorded`（换电时车辆的位置）或 `null`。PUT `{ station, lat, lng }` 标出位置，`lat` 和 `lng` 都为 `null` 时取消标记、重新查询；返回新的 `archive`。`perk` 为免费换电的权益，没有读到时为 `null`：`{ name, count, highwayOnly, first, last, used, left, other }`，`name` 为蔚来的叫法，`count` 为 `null` 表示不限次数（此时 `first`、`last`、`left` 也为 `null`），`first`、`last` 为这一期的首日和末日，`used` 是蔚来的次数加上之后订单里新的免费换电，不限次数时为全部免费的换电，`highwayOnly` 按以前的换电推断，`other` 为最近还在用的另一种没有列出次数的权益。GET 加 `?vehicles=all` 返回账号下每辆车的换电费用（范围和顺序同统计总览）：`{ ok: true, vehicles: [{ name, model, selected, swaps }] }`，`swaps` 只有 `{ cost, saved, benefit }`。`/data/change.json` 里实付比原价少的换电订单另有 `payment: { paid, coveredBy }`，磁盘上的文件不变。 |
| 换电站现在的电池 | `/api/station-live?station=<站名>` 或 `?number=<编号>`（GET） | 仅 Rust 核心 | 实时向蔚来查询。`station` 须是这辆车换过电的站；`number` 为加电地图给出的固定编号（`PS-…`），哪座换电站都可以。`{ ok: true, live: { at, ready, total, waiting, coming, kinds, unnamed } }`：`ready` / `total` 为适合这辆车的可用和全部电池，`waiting` 为排队的车，`coming` 为正在导航前往的车；`kinds` 为各种电池 `{ name, size, fits, ready, total, next }`，适合这辆车的（`fits` 为 `true`）在前，`next` 为没有可用电池时最快一块还要充多久，否则为 `null`；不适合的 `next` 总是 `null`；`unnamed` 为认不出型号的有几块。读不到时 502 和 `error`。 |
| 加电地图 | `/api/station-map?at=<纬度>,<经度>&km=<0.1–100>[&others=1]`（GET） | 仅 Rust 核心 | 实时向蔚来充电地图查询，不带登录，不保存。这四个接口的坐标都是 GCJ-02。`{ ok: true, stations }`，近的在前：`{ id, name, kind, lat, lng, km, closed, hours, tags }`。`id` 是临时编号；`kind` 为 `swap`、`nio`（蔚来充电站）或 `other`，`other` 只在 `others=1` 且不超过 5 公里时有；`km` 为直线距离；`closed` 为现在不能用的原因，能用时为 `null`。参数不对时 400，蔚来不接受请求时 429，读不到时 502。 |
| 一座站的地址 | `/api/station-map/detail?kind=<swap 或 charge>&id=<临时编号>`（GET） | 仅 Rust 核心 | `{ ok: true, detail: { number, address } }`，`number` 为固定编号。 |
| 搜索地名 | `/api/station-map/search?q=<地名>`（GET） | 仅 Rust 核心 | `{ ok: true, places: [{ name, address, lat, lng }] }`，最多 60 个字。 |
| 长途规划 | `/api/route-plan?from=<纬度>,<经度>&to=<纬度>,<经度>&per100=<5–60>&kwh=<10–200>[&fromName=&toName=&model=]`（GET） | 仅 Rust 核心 | `{ ok: true, plans }`，每条 `{ label, km, minutes, refillMinutes, refills, toll, risk, stops, line }`。`stops` 含起点和终点：`{ id, name, kind, lat, lng, note, next }`，`kind` 为 `swap`、`charge` 或 `null`（起点、终点）；`line` 为 `[纬度, 经度]` 的数组。`kwh` 会取整。没有路线时 404，其余错误同加电地图。 |
| 车位 | `/api/parking-spot`（GET / PUT / DELETE） | 仅 Rust 核心 | PUT `{ spot (≤80 字), photo? (JPEG data URL，≤1.5 MB) }`；GET 返回 `spot`，车辆移动后 `moved` 为 true。 |
| 旅途 | `/api/journeys`（GET / PUT） | 仅 Rust 核心 | `{ journeys: [{ id, name (1–40 字), from, to (YYYY-MM-DD), note (≤500 字) }] }`，PUT 整体替换，最多 500 条。行程和补能按日期从现有记录中取。只有车主改过或添加的才保存；自动认出的旅途由页面从行程算出，不在这里。 |
| 车辆调度 | `/api/dispatch`（GET / PUT） | 仅 Rust 核心 | `{ ok: true, dispatch: { settings, cars } }`。`settings`：`homeChargers`（家里能同时充几辆，0 为没有家充，`null` 为未设置，≤20）、`chargeBelow`（电量低于多少该充，`null` 用页面默认值）、`longParkDays`（1–365，默认 7）、`lowVoltageSoc`（1–100，默认 60）；PUT 直接提交这个对象，返回同样的内容。`cars` 为账号里每辆车：`parkedSince`（行驶中或没有记录时为 `null`）、`atLeast`（没有看到停下的时刻）、`place`、`idleSoc`（停放期间掉的电量百分点）、`lowVoltage`（`{ front, rear, at }`，没有读数时为 `null`）。电量和充电状态取自 `/api/tray`。 |
| 固定支出 | `/api/fixed-costs`（GET / PUT） | 仅 Rust 核心 | 车主填写的租金、保险等，以及蔚来账单里的电池租金：后者每期一条，`per` 为 `once`，多一项 `bill`（`billed` 已出账单、`wallet` 办了省钱包、`expected` 还没出账单），不含车主填写过租金的日期，PUT 时忽略。`{ ok: true, fixedCosts: { pickedUp, costs: [{ kind, name, amount, per, from, to }], fuel } }`，PUT 直接提交 `{ pickedUp, costs, fuel }`，整体替换，最多 200 条，有一条无效就都不保存。`kind` 为 `battery` / `insurance` / `other`（`other` 必须有名称，≤40 字）；`amount` 大于 0，不超过 1000000；`per` 为 `month`（按自然月分摊）、`year`（从 `from` 起每年一期）或 `once`；日期为 `YYYY-MM-DD`，不早于 2014 年，`to` 为 `null` 表示一直继续，一次性支出则全部算在 `from` 当天。`fuel` 为车主改过的对比油车 `{ litersPer100Km, pricePerLiter, province }`，前两项大于 0，不超过 50；每一项都可以是 `null`，表示按车型和所在省份的油价自动取，全部没有填写时 `fuel` 为 `null`。 |
| 用车月报 | `/api/monthly-report`（POST） | 仅 Rust 核心 | 按已保存的提醒设置立刻发一份本月至今的月报，本月没有记录时发上个月的。`{ ok: true, report: { title, body }, sent, failed }`：`sent` 为已送达的渠道名，`failed` 为 `[{ name, error }]`。没有可推送的地方或没有记录时返回 400。定时的月报每月 1 日 9:00（北京时间）后发送，已发到哪个月记在账号目录的 `monthly-report.json`。 |
| 露营记录 | `/api/camping`（GET） | 仅 Rust 核心 | `{ ok: true, records }`，新的在前，每次从采样现算。一条是同一次停车里露营模式或对外放电开着的时间，中途关掉不超过 12 小时的合成一条：`startAt`、`endAt`（还开着时为 `null`）、`lastAt`（最后一次采样）、`lat`、`lng`、`place`（围栏名或地名）、`minutes`（开着的时间，关掉的不算）、`campingMinutes`、`dischargeMinutes`、`nights`（凌晨 3 点还开着露营模式的天数）、`startSoc`、`endSoc`、`usedSoc`（用掉的百分点）、`usedMinutes`（对应的时间，不含充电）、`usedKwh`、`charged`（中途充过电）、`dischargeKwh`（按功率累计，没有上报功率时为 `null`）、`maxDischargeW`、`outside`（车外 `[最低, 最高]` 气温，没有时为 `null`）。相隔 6 小时以上的两次采样之间不计。 |
| 停车费 | `/api/parking`（GET） | 仅 Rust 核心 | `{ ok: true, parking: { records, months } }`。`records` 为设置了停车规则的围栏内的停留，新的在前；`months` 为每月停车费与月租合计。统计总览的 `months[].parkingCost` 取自这里。 |
| 车辆状态 | `/api/vehicle-states` | Rust 核心 | 读 SQLite。每段附加首末电量与续航、坐标、`place`（围栏名或地名）、`moved`（期间里程增加，即漏记了行驶）和 `guarded`（守卫模式是否开启过，`null` 表示没有记录）。停车的末值取到里程未变的下次起步采样。加 `?earlier=1` 时，在最前面加上更早的停车，由蔚来的前后两段行程得出：`id` 为 `nio-` 加前一段行程的编号，没有续航和守卫模式；期间推算出充电时，与那次充电的 `id` 相同。 |
| 软件更新 | `/api/software-updates`（GET / PUT） | Rust 核心 | 读 SQLite。`updates` 每条附加 `name`（如 `Cedar 2.0.0`）、`releasedAt`（蔚来的发布时间）和 `note`（`{ text, link }`），未知时为 `null`；`note` 优先用车主保存的，没有时用自动读取的官方公告，此时 `noteByNio` 为 `true`。`earlier` 为开始记录之前的版本 `{ version, name, releasedAt, note, noteByNio }`，新的在前。`coming` 为还没有装好的新版本，没有时为 `null`：字段同 `earlier`，另有 `step`（蔚来的 `fota_status`：6 准备下载、7 正在下载、3 等待安装、4 正在安装）和 `percent`（这一步的百分比，只在下载和安装时有）。PUT `{ version, note: { text (≤20000 字), link (http / https) } }` 保存更新内容，两项都为空时删除，有官方公告时恢复为公告；同名版本的车辆共用一份，返回与 GET 相同。 |
| 车辆设置 | `/api/car-settings` | Rust 核心 | 读写 SQLite。 |
| 全局设置 | `/api/global-settings` | Rust 核心 | 读写 SQLite。界面不再使用，接口和已存的值保留。 |
| 全部导出 | `/api/export`（GET） | Rust 核心 | 账号里的每辆车和老伙伴的全部记录，一个 ZIP（`application/zip`）：每辆车一个文件夹，`行程.csv`、`补能.csv` 等 14 种表和每月一个 `轨迹/YYYY-MM.gpx`，另有 `说明.txt` 写明每一列的意思。表和列定义在 `crates/nio-store/src/export.rs`，没有内容的表不出现。CSV 为 UTF-8 带 BOM，以 `= + - @` 开头的文字前面加单引号；时间是北京时间 `YYYY-MM-DD HH:MM:SS`，空格子表示不知道。`?lang=en` 时表名、列名和说明用英文。只有管理员能用，不进入 OpenAPI。用单独的数据库连接在后台线程读取，不占用其他页面。见 [ADR 0052](../adr/0052-export-everything.md)。 |
| AI 查询的密钥 | `/api/reader`（GET / POST） | Rust 核心 | `{ ok: true, reader: { on, places, usedAt } }`。POST 的 body：`{ on: true }` 生成密钥，原来的失效；`{ on: false }` 关闭；`{ places }` 是否也给地点。刚生成时另有 `key` 和 `address`，密钥之后不再返回。POST 要求同源 `Origin`。不需要蔚来登录，但只有看板的主人能用，家庭成员一律返回 403 和原因。存在数据目录的 `reader.json`，只有密钥的散列。见 [ADR 0055](../adr/0055-ai-reads-records.md)。 |
| AI 查询 | `/mcp`（POST） | Rust 核心 | 模型上下文协议（MCP）的 Streamable HTTP，`Authorization: Bearer <密钥>`，不看 Cookie；这个密钥不能用于其他接口。工具有 `list_cars`、`sum_up`（与统计页同一份数据的合计，另有换电度数、换电省下、同样里程的油费、急加速急减速急转弯和辅助驾驶里程；不写 `car` 就是每辆车各自的行，再加「所有车」，不含车主选了不计入合计的车）和 `read_table`（表和列同全部导出，CSV），都只读。支持 `2026-07-28`（每个请求自带版本，校验 `MCP-Protocol-Version`、`Mcp-Method` 和 `Mcp-Name`）和先握手的 `2025-11-25`、`2025-06-18`、`2025-03-26`；不发 `Mcp-Session-Id`，回答一律是 JSON。没有打开“也允许读取地点”时，没有 `crates/nio-api/src/mcp.rs` 里 `PERSONAL` 的列、地理围栏和旅途。`?lang=en` 时表名、列名和说明用英文。没有开启 → 404；密钥不对 → 401；其他网站的 `Origin` → 403；GET、DELETE → 405；内容超过 64 KB → 413。不进入 OpenAPI。 |
| Home Assistant 的密钥 | `/api/home-assistant`（GET / POST） | Rust 核心 | 与 `/api/reader` 相同，只是密钥另外一个，存在 `home-assistant.json`；`address` 是服务器的地址，不带路径；第一次生成时 `places` 为 `true`。见 [ADR 0058](../adr/0058-home-assistant.md)。 |
| Home Assistant | `/home-assistant/cars`（GET） | Rust 核心 | `Authorization: Bearer <密钥>`，不看 Cookie；这个密钥不能用于其他接口。返回 `{ schema_version: 1, app_version, cars }`，每辆车是 [mqtt.md](mqtt.md) §4.2 的 `state` 载荷加上 `stopped`：`"login"`（蔚来登录已失效）、`"paused"`（这辆车暂停记录）或 `null`。没有读到过的车和已解除绑定的账号不在里面。没有允许位置时 `latitude`、`longitude`、`position_at`、`geofence` 为 `null`。没有开启 → 404；密钥不对 → 401；其他方法 → 405。不进入 OpenAPI。 |
| Home Assistant 的车图 | `/home-assistant/cars/{car_id}/picture`（GET） | Rust 核心 | 规则同上。返回 WebP：有实车图用实车图，没有就用车型图，都没有 → 404。`state` 里的 `picture` 是实车图的版本，变了再来取。 |
| 补能会话 | `/api/energy-summary`、`/api/energy-sessions`、`/api/energy-sessions/{id}`、`/api/energy-sessions/{id}/cost` | Rust 核心 | 含回填与费用覆盖。列表、单条记录、改价返回和汇总与换电档案共用换电电量。`energyKwh` 优先取同一订单的新增电量（`energySource` 为 `order`），其次取同车同一 `startAt` 的可信行程读数差（`trips`），再按至少上升 3 个百分点的车况 SOC 估算（`soc_delta`）。缺失时为 `null`（`none`）。`startSoc`、`endSoc` 独立取自行程或车况，`source` 表示会话来源。单笔保留零和负数，累计补电量只计正增量。仅实付比原价少的换电在列表和单条记录中另有 `discount: { price, coveredBy, benefit }`，其中 `price` 为原价，`coveredBy`、`benefit` 同换电档案。`orderCost`、`cost` 和汇总都是实付。`avgCostPerKwh` 只计费用已知且电量为正的充电和换电，免费换电按 0 元计。单条记录的 `samples` 在有记录时附加电池侧的 `voltage`（V）和 `current`（A）。 |
| 地理围栏 | `/api/geofences`、`/api/geofences/{id}` | Rust 核心 | 含围栏 CRUD 与费用重算。 |
| 备份 / 恢复 | `/api/backup` | Rust 核心 | 18 文件白名单与 20,000,000 字节上限。 |
| 逆地理编码 | `/api/geocode/reverse` | Rust 核心 | 高德 Web 服务或 OpenStreetMap，失败映射为 400 / 502；地图上没有这里的地名时为 404 `no_name`。选中的车在这里停过时，地名存进它的 `place_names`。 |
| 卡片布局 | `/api/card-layout` | Rust 核心 | 读写 `card-layout.json`。 |
| 配置 | `/api/config*`、`/config*` | Rust 核心 | 四段 env 与遮罩规则。 |
| 触发 / 拉取入口 | `/trigger*`、`/api/fetch-*` | Rust 核心 | 车辆、换电、签到、福利和库存任务都由 Rust 执行。 |
| 数据文件 | `/data/*` | Rust 核心 | 通用文件读取由核心提供；登录后只返回当前车辆（签到 / 福利为当前账号）目录下的文件，不存在则 404；`/data/stock-watch.json` 由 Rust 核心的库存监控路由直接提供（见下）。 |
| 静态 SPA | `/`、构建产物、`web/` 静态资源 | Rust 核心 | SPA fallback 与缓存 / CSP 规则保持。 |
| session 路由与登录画面 | `/api/session`、`/api/{login,renew,verify,select,cancel,logout}`、`/auth/login`、`/screen` WebSocket（含 `dash_auth` / `dash_view` / `phase`） | Rust 核心 | 登录直接调用蔚来登录网关（`crates/nio-mated/src/login.rs`）。 |
| 福利 / 盲盒 / 活动 / Radio / 签到抓取与调度 | `/api/welfare`、`/api/welfare/refresh`（福利）；盲盒 / 活动 / Radio / 签到抓取与调度为内部任务，无独立 app-server 路由 | **Rust 核心**（Phase 6 迁移） | 与 `NIO_WELFARE_AUTO_*`、`NIO_MYSTERY_BOX_*`、`NIO_ACTIVITY_*` 等环境变量绑定；盲盒指纹由桌面壳的 WebView 生成；Docker 使用手工填写的值。 |
| 库存监控 | `/api/stock-watch`、`/api/stock-watch/check`、`/api/stock-watch/auth`、`/api/stock-watch/poll-sec`、`/api/stock-watch/ack-alert`、`/data/stock-watch.json` | **Rust 核心**（Phase 6 迁移） | 含其调度器、桌面提醒与 `stock-watch.json` 数据文件特判；sidecar 不再调度或代理这些路由。 |
| 车辆外观图 | `/api/car-images/{key}`（GET） | 仅 Rust 核心 | 蔚来车辆列表返回的实车图（颜色、轮圈与实车一致），`key` 为 `vehicles[].key`，地址由 `vehicles[].image` 给出。首次请求时下载，去白底、裁边后存入该车数据目录；`?size=small` 返回小图。没有图片 → 404 `not_found`；下载或解码失败 → 502 `car_image_failed`。该路由不进入 OpenAPI。 |
| 车辆照片 | `/api/vehicle-photos`、`/api/vehicle-photos/{angle}` | **Rust 核心**（Phase 6 迁移） | 图片校验 / 存储；Docker 的 `?vehicle=` 绑定照片例外由 session 代理保留。 |
| 快速更新 | `/api/quick-auth` | **Rust 核心**（Phase 6 迁移） | 解析 HAR / 槽位、改写 `config.env`、导入 `power.json`，写入 `fetch-log` 并触发换电拉取。 |
| 认证槽位 | `/api/auth-slots` | **Rust 核心**（Phase 6 迁移） | 读取请求作用域内 `auth-slots.json` 快照。 |
| legacy 部署 | `fetch-all.ts --serve` + nginx + QNAP 脚本 | **退役（D7）** | 不迁移、不作为等价基线；`deploy/nginx.conf`、`deploy/qnap-setup.sh`、`deploy/qnap-cron-fetch.sh` 已在 Phase 6 删除。 |

## 7. 版本策略

- **路径 / 方法 / 别名向后兼容**：已冻结的路径、HTTP 方法、别名（`/fetch-log`、`/api/fetch-*` 与 `/trigger*` 等）与状态码语义不得删除或更改；响应字段只做增量添加（客户端忽略未知字段）。已有字段的类型、单位、默认值与空值语义视为冻结。
- **契约版本**：当前为 `1.0.0`（对应基线 `64537d9`）。破坏性变更（删改路径 / 字段 / 类型 / 状态码、改变请求体上限、守卫或 D3 / D7 归属）必须：1) 新增 ADR；2) 更新本文件、OpenAPI 与 `fixtures/shadow/` 影子测试；3) 提升契约版本并在 ADR 中记录兼容 / 迁移方案。纯增量字段或新路由可随同一变更更新文档、OpenAPI 与 `scripts/http-contract.test.ts` 并提升次版本号。
- **自动化守卫**：`scripts/http-contract.test.ts` 解析 `scripts/app-server.ts`（含 `scripts/stock-watch-api.ts`、`scripts/vehicle-photos.ts`、`scripts/card-layout-api.ts`、`scripts/env-config-api.ts`）与 `apps/session/server.ts` 的路由字面量、前缀和路径正则，并与本清单、OpenAPI 路径 / 方法、文档中的请求体上限常量交叉校验。新增未登记的字面量路由、删除已登记路由、OpenAPI 漂移或上限常量改动都会使测试失败；此时必须在同一变更中更新契约与 ADR（如属破坏性变更）。
- **Volatile 字段**：`at`、`exportedAt`、`createdAt`、`updatedAt`、`modifiedAt`、`mtime` 及 `fetch-log` 的运行时条目属于时钟 / 运行态数据；影子比对按 `docs/rust-tauri-migration-plan.md` §4.8 的 volatile 规则归一化后再比较。
- **D7 legacy**：`scripts/fetch-all.ts --serve`、`deploy/nginx.conf`、`deploy/qnap-*.sh` 不在本契约的兼容承诺内。`deploy/` 旧文件已删除；`--serve` 仅保留给本地前端开发使用。
