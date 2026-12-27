# ADR 0001：D3 侧功能去留

> 决策：D3（侧功能去留） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

Accepted（已裁决并冻结），Phase 1 出口生效。适用于 Phase 4 的 `nio-api` / `nio-mated` 路由归属；Node sidecar 中保留的侧功能在 Phase 6 复审。

2026-12-26（Phase 6）：第 2 节列出的侧功能，以及配置、备份、存储文件和卡片布局路由，已全部迁入 Rust，常驻的 Node sidecar 已移除。Node 只在登录、官网会话检查和生成盲盒指纹时由 `nio-mated` 临时启动，完成后退出。以下保留原裁决内容作为记录。

2026-12-26（Phase 6 收尾）：登录协议已迁入 Rust（`crates/nio-mated/src/login.rs`），运行环境不再包含 Node、Playwright 与 Chromium，也不再有辅助进程；Node 只用于构建前端。官网没有延长登录的接口（公开脚本与登录后的实际请求中均未发现，已保存的登录也从未换发），因此会话检查改为用车辆列表接口确认登录是否有效。盲盒指纹由 Mac 桌面壳的系统 WebView 生成，Docker 使用手工填写的值（2026-12-27 起由镜像自带的浏览器生成，见 [ADR 0018](0018-docker-mystery-box-browser.md)）。

## Context（背景）

- 迁移计划 §4.2 要求给出 `app-server.ts`、`apps/session/server.ts` 与 legacy `fetch-all.ts --serve` 三套入口的逐组路由表，并标明 **Rust 冻结 / sidecar 代理 / 退役**；D3 必须在 Phase 1 出口前裁决，否则路由表无法冻结（§13）。
- 侧功能（福利、盲盒、活动、Radio、签到抓取与调度、库存监控、车辆照片、快速更新、认证槽位）与 NIO 网关、环境变量及 Node 侧调度代码耦合较深，在迁移计划 §6 中属于 P2。若全部在 Phase 4 迁入 Rust，会扩大范围并阻塞核心迁移（风险 #7）。
- 基准入口为 `scripts/app-server.ts` 与 `apps/session/server.ts`；legacy `scripts/fetch-all.ts --serve` + nginx + QNAP 脚本按 D7 退役（见 [ADR 0003](0003-d7-legacy-deploy.md)）。
- 登录浏览器 worker（`apps/session/browser.ts` 的 Playwright / Chromium / Xvfb / x11vnc）按迁移计划 §3.3 / §3.4 作为内部 sidecar 保留；它与本 ADR 的“侧功能 Node sidecar”是两回事。

## Decision（决策）

### 1. Phase 4 由 Rust 核心实现并冻结

公开路径、方法、状态码、错误 JSON、响应头、请求体上限与鉴权语义保持不变（详见 [http-api.md](../contracts/http-api.md) §6）：

| 路由族 / 能力 | 路由 |
|---|---|
| 健康检查 | `/health` |
| 拉取日志 | `/api/fetch-log`、别名 `/fetch-log` |
| 存储文件 | `/api/storage-files` |
| 签到历史读取 | `/api/checkin-history`（**仅读取**；签到抓取与调度归 sidecar） |
| 托盘聚合 | `/api/tray` |
| 统计 | `/api/analytics` |
| 行程 | `/api/drives`、`/api/drives/{id}` |
| 车辆状态 / 软件更新 | `/api/vehicle-states`、`/api/software-updates` |
| 车辆 / 全局设置 | `/api/car-settings`、`/api/global-settings` |
| 补能 | `/api/energy-summary`、`/api/energy-sessions`、`/api/energy-sessions/{id}`、`/api/energy-sessions/{id}/cost` |
| 围栏 | `/api/geofences`、`/api/geofences/{id}` |
| 备份 / 恢复 | `/api/backup` |
| 逆地理编码 | `/api/geocode/reverse` |
| 卡片布局 | `/api/card-layout` |
| 配置 | `/api/config*`、`/config*` |
| 触发 / 拉取入口 | `/trigger*`、`/api/fetch-*`（公开 HTTP 入口归 Rust；sidecar 负责的任务由核心调用其调度器 / worker，不改变 HTTP 语义） |
| 数据文件 | `/data/*`（通用文件读取；`/data/stock-watch.json` 例外，随 `stock-watch*` 归 sidecar） |
| 静态 SPA | `/`、构建产物、`apps/web/` 静态资源与 SPA fallback |
| session 路由与登录画面 | `/api/session`、`/api/{login,renew,verify,select,cancel,logout}`、`/auth/login`、`/screen` WebSocket（含 `dash_auth` / `dash_view` / `phase` 校验） |

`/screen` 的登录浏览器 worker 作为内部 sidecar 保留；路由、状态机、加密存储与调度由 Rust 接管。

### 2. 保留为 Node sidecar（Phase 4 保留，Phase 6 复审）

Docker 形态下由 Rust 核心同源代理到 sidecar；Phase 6 再逐项裁决迁 Rust 或退役，期间不新增范围：

| 路由族 / 能力 | 路由 / 内部任务 |
|---|---|
| 福利、盲盒、活动、Radio、签到抓取与调度 | `/api/welfare`、`/api/welfare/refresh`；盲盒 / 活动 / Radio / 签到抓取与调度为内部任务（无独立 app-server 路由），涉及 `fetch-welfare.ts`、`nio-welfare.ts`、`nio-mystery-box.ts`、`mystery-box-blackbox.ts`、`nio-radio.ts`、`nio-activity.ts`、`fetch-checkin.ts`、`checkin-schedule.ts`、`nio-checkin.ts` |
| 库存监控 | `/api/stock-watch`（GET）、`/api/stock-watch/check`（POST）、`/api/stock-watch/auth`（PUT）、`/api/stock-watch/poll-sec`（PUT）、`/api/stock-watch/ack-alert`（POST）、`/data/stock-watch.json`；含调度器与 `stock-watch.json` 数据文件特判 |
| 车辆照片 | `/api/vehicle-photos`（GET）、`/api/vehicle-photos/{angle}`（GET / PUT / DELETE）；Docker 的 `?vehicle=` 绑定照片例外由 session 代理保留 |
| 快速更新 | `/api/quick-auth`（解析 HAR / 槽位并改写 `config.env`、触发拉取） |
| 认证槽位 | `/api/auth-slots`（读取 `auth-slots.json` 快照） |

### 3. 退役

legacy `scripts/fetch-all.ts --serve` + nginx + QNAP 脚本（`deploy/nginx.conf`、`deploy/qnap-setup.sh`、`deploy/qnap-cron-fetch.sh` 及 legacy `fetcher + nginx` 拓扑）按 D7 退役：不迁移、不作为等价基线、不进入 OpenAPI 与影子比对，迁移 / 删除在 Phase 6 执行（见 [ADR 0003](0003-d7-legacy-deploy.md)）。

### 4. 变更规则

D3 路由归属变化属于 HTTP API 契约破坏性变更：必须新增 ADR，更新 [http-api.md](../contracts/http-api.md)、`http-api.openapi.json`、`scripts/http-contract.test.ts` 与影子测试，并提升契约版本。

## Consequences（影响）

- 公开 HTTP 路径与响应形状保持不变；前端与 `apps/web` 不需要感知实现归属。
- Phase 4 的 Docker 镜像在 Phase 6 前仍需 Node 运行时承载 sidecar 侧功能；sidecar 进程边界、同源代理与权限隔离需在 Phase 4 设计并测试。
- Rust 核心拥有 `/trigger*`、`/api/fetch-*` 与 `/data/*` 等公开入口，但可委派给 sidecar，避免前端直接依赖 sidecar 地址。
- 侧功能不再扩张；Phase 6 前不得借迁移之机顺手改造福利 / 盲盒 / 活动 / 库存行为。
- legacy 部署不再获得兼容承诺与修复；运维文档应引导用户使用 `apps/session` 单服务形态。
- 签到历史读取与签到抓取分属 Rust 与 sidecar，需要保持同一作用域 / 时间语义与数据文件布局。

## Related（关联）

- [http-api.md](../contracts/http-api.md)（§6 路由族归属、§7 版本策略）
- [ADR 0003：D7 legacy 部署](0003-d7-legacy-deploy.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§3.3、§3.4、§4.2、§6、§13 D3）
- [architecture-roadmap.md](../architecture-roadmap.md)
