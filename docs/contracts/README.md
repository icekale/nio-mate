# NIO Mate 契约索引（Phase 1）

> TypeScript 核心已于 2026-12-26 退役。本目录引用的 `scripts/*.ts` 与旧会话服务路径指提交 `890b813` 及更早的代码；当前实现位于 `crates/`。环境变量契约已按 Rust 实现重写。

> 状态：**Phase 1 契约冻结** · 契约版本：**v1** · 日期：2026-12-24
> 冻结基线：`main @ 4291f72`（Phase 1 契约提交，基于 `64537d9`）：`docs/contracts/`、`docs/adr/`、`fixtures/`、`scripts/scope.ts`、`scripts/paths.ts`、`scripts/analytics-store.ts` 的 schema 版本 / pragma 改动、`scripts/shadow-*.ts` 与契约测试。
> 规划与决策背景：[rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)、[architecture-roadmap.md](../architecture-roadmap.md)。

本目录冻结迁移计划 §4 的 Phase 1 产物：可读契约文档 + 机器可读 schema / DDL / OpenAPI + 脱敏夹具。迁移、Rust 实现、Tauri 壳与后续阶段以本目录为规格来源；任何冻结后的契约变更按文末版本策略执行。

## 1. 契约索引

| 契约 | 机器可读 / 夹具 | 覆盖范围 | 主要守卫测试 |
|---|---|---|---|
| [sqlite.md](sqlite.md) | [sqlite.ddl.sql](sqlite.ddl.sql) | 15 张表与 8 个索引、连接 pragma、`PRAGMA user_version = 1` 与幂等 v0 → v1 迁移、保留策略、派生 / 补能语义、作用域列 | `scripts/sqlite-contract.test.ts`、`scripts/analytics-store.test.ts`、`scripts/analytics-retention.test.ts`、`scripts/vehicle-log.test.ts`、`scripts/energy-log.test.ts` |
| [http-api.md](http-api.md) | [http-api.openapi.json](http-api.openapi.json) | 基准入口 A（`scripts/app-server.ts`）与 B（`apps/session/server.ts`）、错误信封、响应头、请求体上限、多车寻址、D3 / D7 路由族归属、无 SSE 决策、契约版本 `1.0.0` | `scripts/http-contract.test.ts`、`scripts/app-server.test.ts` |
| [env.md](env.md) | [env.schema.json](env.schema.json) | 全部 `NIO_*` 变量、兼容别名、动态前缀、默认值 / 上下限、布尔约定、四段 `/api/config` 与遮罩、加载优先级、`NIO_APP_MODE` 分支、`NIO_SHADOW_*` 测试专用允许列表 | `scripts/env-contract.test.ts`、`scripts/env-config-api.test.ts` |
| [files.md](files.md) | — | 运行形态与目录布局、逐文件 JSON 契约、`/data/*` 白名单、车辆照片、备份包 v1 与 D10、完整 SQLite 快照与迁移回滚 | `scripts/scope.test.ts`、相关文件 / 路由测试 |
| [scope.md](scope.md) | — | 作用域 canonical key（`profile` / `vehicleId`）、`local` / `default` / legacy `account` 目录兼容读取、禁止混用、一次性归一化指引 | `scripts/scope.test.ts` |
| [session-format.md](session-format.md) | [fixtures/session/vectors.json](../../fixtures/session/vectors.json) | Electron JSON v2 envelope 与 Docker 二进制 envelope、AES-256-GCM 固定向量、`session.key` 管理矩阵、Cookie 解析与 `profile` / `vehicleKey`、`dash_auth` / `dash_view` | `scripts/session-vectors.test.ts`、`scripts/local-crypto.test.ts`、`scripts/nio-session.test.ts`、`apps/session/account.test.ts` |
| [external-apis.md](external-apis.md) | [fixtures/external/notifications.json](../../fixtures/external/notifications.json) | 桌面账号请求白名单与签名 / 错误分类、登录与续期、换电 / 签到 / 福利 / 盲盒 / 活动 / Radio、高德逆地理、库存、Webhook payload、车况提醒、32,000 字符请求体截断 | `scripts/external-contract.test.ts`、`scripts/nio-signing.test.ts`、`scripts/vehicle-alerts.test.ts` |
| [desktop-ipc.md](desktop-ipc.md) | — | `window.nioAccount` / `window.nioTray` 形状与事件、主窗口 / 托盘面板 / 菜单 / 通知、`window-state.json`、Tauri 映射与 React 源码零改动规则 | `scripts/tray-panel.test.ts`、`src/lib/window-state.test.ts` |
| [mqtt.md](mqtt.md) | [fixtures/mqtt/state-example.json](../../fixtures/mqtt/state-example.json)、[fixtures/mqtt/discovery-example.json](../../fixtures/mqtt/discovery-example.json) | 新设计契约（无 TS oracle）：主题 `${prefix}/cars/${car_id}/*`、retain / QoS、payload `schema_version: 1`、HA discovery、broker 策略、未来 `NIO_MQTT_*` 与版本化规则 | 当前无运行时实现；首次实现时补事件 fixtures 与契约测试 |
| [shadow.md](shadow.md) | [fixtures/shadow/](../../fixtures/shadow/) | D13 影子语料与确定性：manifest schema、固定 `TZ=Asia/Shanghai` 与 `NIO_SHADOW_NOW` preload、canonical 快照、`VOLATILE_FIELDS`、浮点容差、变异校验、Rust 比对方式与生产快照指引 | `scripts/shadow-compare.test.ts` |
| [fixtures/](../../fixtures/) | 见 §1.1 | 脱敏响应 / 通知 payload、会话固定向量、MQTT 样例、影子场景语料 | 由各契约测试与 `scripts/shadow-compare.test.ts` 读取 |

### 1.1 夹具目录（[fixtures/](../../fixtures/)）

- [fixtures/session/vectors.json](../../fixtures/session/vectors.json)：会话加密 / 密钥固定向量与行为矩阵。
- [fixtures/external/notifications.json](../../fixtures/external/notifications.json)：各 Webhook 目标的 payload 样例（固定 `now`）。
- [fixtures/mqtt/state-example.json](../../fixtures/mqtt/state-example.json)、[fixtures/mqtt/discovery-example.json](../../fixtures/mqtt/discovery-example.json)：MQTT state 与 Home Assistant discovery 规范样例。
- [fixtures/shadow/](../../fixtures/shadow/)：影子场景语料，`scenarios/<id>/manifest.json` + `expected.json`；当前包含 `charge-drive-charge`、`swap-order-enrichment`、`edge-cases`。
- 脱敏真实响应与黄金样例随各契约补充；`fixtures/` 只提交合成 / 脱敏数据，不提交真实 token、账号、手机号、VIN、精确家庭地址或数据库文件。

## 2. 冻结基线与契约版本

- **代码基线**：`main @ 4291f72`（Phase 1 契约冻结；前一基线 `64537d9` 为 Phase 0 收口）。各契约文档顶部标注自身基线；涉及 Phase 1 新行为的部分（`PRAGMA user_version = 1`、连接 pragma、作用域规范化、影子工具）以本批提交后的代码与契约为准。
- **契约版本**：整体冻结基线记为 **v1**。各产物保留自己的版本字段：

| 产物 | 版本字段 / 当前值 |
|---|---|
| SQLite | `PRAGMA user_version = 1`（`scripts/analytics-store.ts` 的 `SCHEMA_VERSION = 1`） |
| HTTP API | 契约版本 `1.0.0`（[http-api.md](http-api.md) §7、[http-api.openapi.json](http-api.openapi.json) `info.version`） |
| 环境变量 | [env.schema.json](env.schema.json) `version: 1` |
| MQTT payload | 顶层 `schema_version: 1`（主题布局见 [mqtt.md](mqtt.md) §3、§7） |
| JSON 备份包 | `format: "nio-mate-backup"`、`version: 1`（[files.md](files.md) §7.3） |
| 会话 / 影子夹具 | 固定向量与场景 `expected.json`；变更须同步契约与测试 |

- **基线入口**：`scripts/app-server.ts`（桌面 / 内部，基准 A）与 `apps/session/server.ts`（Docker 会话 / 网页，基准 B）。legacy `scripts/fetch-all.ts --serve` + nginx + QNAP 脚本按 D7 退役，不是等价基线、不进入 OpenAPI 与影子比对。

## 3. 版本策略

1. **通用规则**：任何冻结后的契约变更（字段、路由、schema、语义、默认值、D3 / D7 归属等）必须：
   - 新增 ADR（`docs/adr/`）；
   - 同步更新契约文档与机器可读产物（DDL / OpenAPI / Schema / fixtures）；
   - 更新影子测试 / 黄金样例与对应契约测试；
   - 提升受影响的版本字段，并在 ADR 中记录兼容 / 迁移与回滚方案。
2. **SQLite**：唯一的 schema 版本是 `PRAGMA user_version`。任何表 / 列 / 索引 / 约束 / 存储语义变更都必须递增 `SCHEMA_VERSION`、为旧版本补幂等迁移（`N → N+1`）、绝不覆盖或降级更高版本，并更新 [sqlite.md](sqlite.md) / [sqlite.ddl.sql](sqlite.ddl.sql) 与 `scripts/sqlite-contract.test.ts`（[sqlite.md](sqlite.md) §2.3）。“旧 TS 读新库”只依赖写语句显式列名、读映射忽略未知列等增量兼容，不是契约保证，仍需 ADR 说明。
3. **HTTP API**：路径、方法、别名、状态码与响应字段只做向后兼容的增量添加（客户端忽略未知字段）；已有字段的类型、单位、默认值与空值语义冻结。破坏性变更（删改路径 / 字段 / 类型 / 状态码、改变请求体上限、守卫、D3 / D7 归属）必须经 ADR、更新文档 / OpenAPI / 影子测试并提升契约版本；纯增量可提升次版本号。`scripts/http-contract.test.ts` 交叉校验源码路由、文档路由与 OpenAPI。
4. **MQTT**：JSON payload 以 `schema_version: 1` 为基线；向后兼容的可选字段 / 新事件 / 新主题不提升版本；破坏性字段 / 状态 / 语义变更提升 `schema_version`；主题布局破坏性变更使用新版本段（例如 `${prefix}/v2/cars/...`），v1 主题至少保留一个发布周期。所有变更需 ADR、更新 [mqtt.md](mqtt.md) 与 fixtures 及验收用例；因无 TS oracle，变更以契约为准。
5. **备份、文件、环境变量、会话与 IPC**：备份包白名单 / 语义变更必须递增 `version` 并保留 v1 读取兼容（[ADR 0006](../adr/0006-d10-backup-scope.md)）；JSON 文件布局 / 名称 / 上限、`NIO_*` 变量与遮罩、会话 envelope 与密钥行为、桌面 IPC 形状的变更同样走 ADR + 契约更新 + 契约测试；会话格式写入保持原格式，不静默迁移。
6. **影子语料（D13）**：`VOLATILE_FIELDS`、浮点容差、场景 manifest、预期快照或比对规则的变化必须更新 `scripts/shadow-compare.test.ts` 与 [shadow.md](shadow.md)；属于契约级变更时按上述通用规则走 ADR 与版本更新。

## 4. 验证命令

以下命令均从仓库根目录运行，只跑对应契约测试；完整回归由 CI 执行 `npm test`。

```bash
# SQLite schema / DDL / user_version / 作用域
node --import tsx --test scripts/sqlite-contract.test.ts
node --import tsx --test scripts/scope.test.ts

# HTTP API 与 OpenAPI
node --import tsx --test scripts/http-contract.test.ts

# 环境变量与配置
node --import tsx --test scripts/env-contract.test.ts scripts/env-config-api.test.ts

# 会话格式与加密向量
node --import tsx --test scripts/session-vectors.test.ts scripts/local-crypto.test.ts scripts/nio-session.test.ts apps/session/account.test.ts

# 外部 API、通知与请求体截断
node --import tsx --test scripts/external-contract.test.ts scripts/nio-signing.test.ts scripts/vehicle-alerts.test.ts

# 影子语料、确定性与变异校验
node --import tsx --test scripts/shadow-compare.test.ts

# 桌面 IPC / 窗口行为相关回归
node --import tsx --test scripts/tray-panel.test.ts src/lib/window-state.test.ts

# 类型检查
npm run typecheck
```

影子比对 CLI（详情见 [shadow.md](shadow.md) §7、§9）：

```bash
# 用 TS oracle 现场回放并与基线比较
tsx scripts/shadow-compare.ts --scenario charge-drive-charge

# 比较 Rust（或其它实现）生成的快照
tsx scripts/shadow-compare.ts --scenario <id|dir> --actual /tmp/rust-snapshot.json
```

退出码：`0` 一致、`1` 不一致（stdout 输出 diff 数组）、`2` 参数 / IO / 解析错误。`--update` 仅用于更新 TS 基线，不能与 `--actual` 同时使用，也不得用于掩盖真实差异。

## 5. 决策与评审清单

| 决策 | ADR | 状态 | 落点 / 验证 |
|---|---|---|---|
| D3 侧功能去留 | [0001](../adr/0001-d3-side-features.md) | 已裁决（Phase 1） | [http-api.md](http-api.md) §6 路由族归属；Rust 核心 / Node sidecar / legacy 退役三组清单 |
| D6 SQLite 驱动与并发模型 | [0002](../adr/0002-d6-sqlite-driver.md) | 已裁决（Phase 1） | `rusqlite`（bundled）+ 单写者线程 / 队列、WAL、`busy_timeout = 5000`、`user_version` 迁移；`sqlx` 为备选；Rust 实现于 Phase 3 |
| D7 legacy 部署 | [0003](../adr/0003-d7-legacy-deploy.md) | 已裁决（Phase 1） | 收敛到 `apps/session` 单服务；legacy `fetch-all --serve` + nginx + QNAP 弃用，Phase 6 清理 |
| D8 Postgres / Grafana / Mosquitto | [0004](../adr/0004-d8-mqtt-observability.md) | 已裁决（Phase 1） | 可选、默认关闭、外部 broker 优先；MQTT 按新设计契约（无 TS oracle）+ fixtures 冻结，版本化规则见 [mqtt.md](mqtt.md) §7 |
| D9 schema 语义与作用域 | [0005](../adr/0005-d9-schema-semantics.md) | 已裁决并落盘 | `energy_sessions` / `energy_samples` / `geofences` / `energy_backfill_state`；`user_version = 1`；`vehicle_states` 四态；`positions` 字段不变且不自动清理；[scope.md](scope.md) |
| D10 备份范围 | [0006](../adr/0006-d10-backup-scope.md) | 已裁决（Phase 1） | 备份包 v1（18 文件、20MB）不变；SQLite / 会话完整快照独立流程见 [files.md](files.md) §8 |
| D13 影子比对语料与确定性 | [0007](../adr/0007-d13-shadow-corpus.md) | 已裁决（Phase 1） | [shadow.md](shadow.md)、[fixtures/shadow/](../../fixtures/shadow/)、`scripts/shadow-preload.ts` / `shadow-run.ts` / `shadow-compare.ts`；固定 `TZ=Asia/Shanghai`、`NIO_SHADOW_NOW`、`VOLATILE_FIELDS`、容差 `0.01`、变异校验；TS 为 oracle |

评审确认：

- [x] 契约文档、机器可读产物（DDL / OpenAPI / Schema）与 fixtures 齐全，链接可达。
- [x] 已提供各契约测试与 `npm run typecheck` 检查；§4 命令覆盖 SQLite、HTTP、env、scope、session、external、shadow 与桌面关键回归，完整回归 `npm test` 由 CI 执行。
- [x] D3 / D6 / D7 / D8 / D9 / D10 / D13 均有对应 ADR 与决策记录。
- [x] legacy 部署明确退出等价基线（D7）；Docker 基准为 `apps/session` 单服务。
- [x] 冻结后变更流程已写入 §3：ADR + 契约 / 夹具 / 影子测试更新 + 版本递增。
- [ ] Phase 3 / Phase 4 实现验证（Rust 影子比对、API / JSON 文件级影子语料扩展、MQTT 首次实现与事件 fixtures）——后续阶段执行。

## 6. ADR 列表

- [ADR 0001：D3 侧功能去留](../adr/0001-d3-side-features.md)
- [ADR 0002：D6 SQLite 驱动与并发模型](../adr/0002-d6-sqlite-driver.md)
- [ADR 0003：D7 legacy 部署收敛与退役](../adr/0003-d7-legacy-deploy.md)
- [ADR 0004：D8 可观测性组件与 MQTT 契约](../adr/0004-d8-mqtt-observability.md)
- [ADR 0005：D9 schema 语义与作用域规范化](../adr/0005-d9-schema-semantics.md)
- [ADR 0006：D10 备份范围](../adr/0006-d10-backup-scope.md)
- [ADR 0007：D13 影子比对语料与确定性](../adr/0007-d13-shadow-corpus.md)
- [ADR 0008：D1 桌面登录架构](../adr/0008-d1-desktop-login.md)（Proposed，Phase 2 草案）
- [ADR 0009：D2 桌面前端 origin](../adr/0009-d2-desktop-origin.md)（Proposed，Phase 2 草案）
- [ADR 0010：D1 Chromium sidecar 预算](../adr/0010-d1-chromium-sidecar-budget.md)（Proposed，Phase 2 草案）
- [ADR 0011：D4 macOS 发布打包、签名与公证](../adr/0011-d4-macos-release-packaging.md)（Proposed，Phase 2 草案）
- [ADR 0012：D5 Tauri identifier、userData 路径与数据目录迁移](../adr/0012-d5-identifier-datadir-migration.md)（Proposed，Phase 2 草案）
- [ADR 0013：F1 通知点击回调的 Phase 2 降级决策](../adr/0013-f1-notification-degradation.md)（Proposed，Phase 2 草案，待批准）
