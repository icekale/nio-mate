# 作用域规范化契约（Scope）

> 状态：Phase 1 契约冻结（D9 作用域规范化的落地规则）
> 权威实现：`scripts/scope.ts`（canonical key 与目录解析）、`scripts/paths.ts`（`getDataDir()` 接入）
> 关联文档：[files.md](files.md)（目录布局、逐文件契约与备份）
> 基线：`main @ 64537d9` 加本次作用域规范化改动
>
> 注：文中引用的 `electron/` 源码已在 Phase 6 删除，最后一版见提交 `980a3fb`；本文保留作行为基线。

## 1. Canonical key

作用域由两个字符串组成，任何落盘数据与查询都以这两个键为准：

| 键 | 取值来源 | 缺省 / 空值规则 |
|---|---|---|
| `profile` | 有活动会话时取 `SavedLogin.profile`（`scripts/nio-session.ts`）；无会话时为 `LOCAL_PROFILE` | `login?.profile \|\| "local"` |
| `vehicleId` | 有活动会话且已选车时取 `SavedLogin.vehicleId`；未选车或无会话时为 `DEFAULT_VEHICLE` | `login?.vehicleId \|\| "default"` |

常量定义在 `scripts/scope.ts`：

- `LOCAL_PROFILE = "local"`：未登录 / 无 profile，与 SQLite / API 侧的 `local` 一致。
- `DEFAULT_VEHICLE = "default"`：已知账号但尚未选定车辆，与 SQLite / API 侧的 `default` 一致。
- `LEGACY_VEHICLE_DIR = "account"`：旧版无 `vehicleId` 会话使用的目录名，只能作为文件目录兼容回退，不得再作为新作用域值写入。

`profile` 不是用户名或手机号。`NioSession.connect()` 在 `login.userId` 存在时取 `sha256(userId)` 的前 24 位十六进制，否则取 `randomUUID()`；同一官网账号保持稳定 profile。`SavedLogin.vehicleId` 为 `string | null`，由 `NioSession.setCars(cars, selected)` 选定：优先所选车辆或原选中车辆，只有一辆车时自动选中，否则为 `null`（多车未选）。

`canonicalScope(login?)` 返回 `{ profile, vehicleId }`：

```ts
canonicalScope(login?: ScopeLogin | null): { profile: string; vehicleId: string }
// { profile: login?.profile || "local", vehicleId: login?.vehicleId || "default" }
```

`vehicleDirName(vehicleId?)` 返回目录段：`vehicleId || "default"`。

## 2. 目录解析规则

`resolveVehicleDataDir(baseDataDir, login)` 与 `paths.ts#getDataDir()` 的行为：

| 会话状态 | `getDataDir()` | 说明 |
|---|---|---|
| 无会话（含 `activeSession()` 为 `null`） | `baseDataDir` | 手动配置 / CLI 模式保持原样；`baseDataDir = env.NIO_DATA_DIR ?? <projectRoot>/data` |
| 有会话且 `login.vehicleId` 非空 | `<dirname(baseDataDir)>/profiles/<profile>/<vehicleId>` | 与旧实现一致 |
| 有会话但无 `vehicleId` | `<dirname(baseDataDir)>/profiles/<profile>/default` | canonical 目录 |
| 有会话但无 `vehicleId`，canonical `default` 目录不存在，且旧版 `profiles/<profile>/account` 目录存在 | `<dirname(baseDataDir)>/profiles/<profile>/account` | 读 + 写沿用旧目录，**不自动改名** |

规则细节：

1. 只有“有会话且无 `vehicleId`”才检查 legacy 回退；一旦有 `vehicleId`，直接进入 `profiles/<profile>/<vehicleId>`，即使同 profile 下存在 `account/` 也不会命中。
2. canonical `profiles/<profile>/default` 与 legacy `profiles/<profile>/account` 同时存在时，canonical 优先。
3. 解析本身只读 `fs.existsSync`，不会创建目录、不会重命名、不会迁移文件。
4. `getAccountDir()`（`scripts/paths.ts` 内部）仍为：有会话时 `path.dirname(getDataDir())`，无会话时 `getDataDir()`。因此无论走到 `default` 还是 legacy `account`，账号级文件都落在 `profiles/<profile>/` 下。账号级文件：`checkin.json`、`last-fetch-checkin.json`、`checkin-history.json`、`welfare.json`；卡片布局 `card-layout.json` 也由 `getCardLayoutFile(getDataDir()) = dirname(getDataDir())/card-layout.json` 落在 profile 层。

## 3. 各产品的作用域来源

按下表核对每个入口；文件路径和 SQLite 键必须来自同一个活动会话的 `canonicalScope`。

| 产品 / 入口 | 落点 | 作用域来源（当前实现） |
|---|---|---|
| 文件目录（`scripts/paths.ts`） | `getDataDir()`、`getAccountDir()` 下的 JSON | `resolveVehicleDataDir(base, activeSession()?.login)`；见 §2 |
| SQLite / API（`scripts/analytics-store.ts`、`scripts/app-server.ts`） | SQLite 表；`/api/analytics`、`/api/checkin-history`、`/api/drives`、`/api/drives/:id`、`/api/vehicle-states`、`/api/software-updates`、`/api/car-settings`、`/api/energy-*`、`/api/geofences*` | `currentProfileName() = activeSession()?.login?.profile ?? "local"`；`vehicleId = activeSession()?.login?.vehicleId ?? "default"`。表 `vehicle_snapshots`、`vehicle_daily`、`positions`、`drives`、`vehicle_states`、`software_updates`、`car_settings`、`energy_sessions`、`energy_samples`、`geofences`、`energy_backfill_state` 使用 `(profile, vehicle_id)`；`checkin_records`、`orders` 只用 `profile` |
| 车况拉取（`scripts/fetch-vehicle.ts#persistVehicle`） | `vehicle.json`、`history.json`、`last-fetch.json` 等文件；SQLite `vehicle_snapshots` / `positions` 及派生表；补能同步 | `login = activeSession()?.login`；`profile = login?.profile ?? "local"`，`vehicleId = login?.vehicleId ?? "default"`。已选车时还会用 `matchesVehicle()` 拒绝其他车辆的响应；SQLite 与 `syncEnergyFromPositions({ profile, vehicleId })` 使用同一组值 |
| 换电 / 订单拉取（`scripts/fetch-change.ts#persistLedger`） | `change.json`、`change-ledger.json`、`change-ledger-state.json`、`last-fetch-change.json`；SQLite `orders`；换电补能会话 | `login = activeSession()?.login`；`recordOrdersToDb(orders, login?.profile)`（缺省在 `analytics-store` 回落 `local`）；`syncSwapOrders(orders, { profile: login?.profile ?? "local", vehicleId: login?.vehicleId ?? "default" })` |
| 签到（`scripts/fetch-checkin.ts`、`scripts/checkin-schedule.ts`） | `checkin.json`、`last-fetch-checkin.json`、`checkin-history.json`；SQLite `checkin_records`；`/api/checkin-history` | 文件走 `getAccountDir()`，即 `profile` 级、跨车辆共享；`recordCheckinHistory({ profile: activeSession()?.login?.profile })` 缺省 `local`；不写入 vehicleId |
| 福利（`scripts/fetch-welfare.ts`） | `welfare.json`；福利自动化状态 `auto`；`/api/welfare`、`/api/welfare/refresh` | 文件走 `getWelfareFile() = getAccountDir()/welfare.json`，profile 级、跨车辆共享；自动化开关来自当前 env 文件；不写入 vehicleId，无独立 SQLite 表 |
| 行程 / 每日里程 / 家充桩（`scripts/vehicle-extra.ts`、`scripts/power-home.ts`） | `journey.json`、`journey-history.json`、`daily.json`、`daily-history.json`、`power.json` | 均经 `getDataDir()` 落到车辆级；行程 / 每日补充接口在已选车时拒绝其他 `vehicle_id` 的响应；家充 `power.json` 由 HAR 导入写当前 `getDataDir()` |
| 通知（`scripts/notify.ts`、`scripts/analytics-store.ts`） | SQLite `notifications`；Webhook 配置 `NIO_NOTIFY_WEBHOOK` | **现状为全局**：`notifications` 表只有 `id, at, tag, title, body`，无 `profile` / `vehicle_id`；`analyticsSummary()` 统计全部通知；Webhook 地址来自当前 env 文件。车辆告警状态 `vehicle-alerts.json` 与库存状态 `stock-watch.json` 则按 `getDataDir()` 分车辆 |
| 库存监控（`scripts/stock-watch.ts`、`scripts/stock-watch-api.ts`） | `stock-watch.json`；Cookie / Token / 轮询间隔写入 env 文件 | `getStockWatchFile() = getDataDir()/stock-watch.json`，故为车辆级；`NIO_STOCK_WATCH_COOKIE`、`NIO_STOCK_WATCH_TOKEN`、`NIO_STOCK_WATCH_POLL_SEC` 在 `getEnvFilePath()`（桌面全局 `config.env`，Docker 会话按登录 profile 的 `/data/profiles/<profile>/config.env`） |
| 以前上传的车辆照片（已停用，见 [files.md](files.md) §5） | `<getDataDir()>/vehicle-photos/<angle>.<ext>` | 车辆级；`app-server.ts` 传入 `getDataDir()` |
| 车辆提醒（`scripts/vehicle-alerts.ts`） | `vehicle-alerts.json` | 车辆级；`options.dataDir ?? getDataDir()` |
| 接口授权槽位（`scripts/auth-slots.ts`） | `auth-slots.json` | 车辆级；`getDataDir()/auth-slots.json` |
| 卡片布局（`scripts/card-layout-api.ts`） | `card-layout.json` | `getCardLayoutFile(getDataDir()) = dirname(getDataDir())/card-layout.json`；有会话时位于 `profiles/<profile>/`，同 profile 各车共享；无会话时为 `dirname(baseDataDir)` |
| 备份（`scripts/app-server.ts`） | `/api/backup` GET / POST | 请求时按当前 `activeSession()` 解析 `backupTargets()`；包内没有显式 scope 字段，只包含当前车辆目录 + 当前 profile 账号文件 + 当前 profile 卡片布局 |
| 托盘 / 存储文件面板 | `buildTrayDashboard({ dataDir: getDataDir(), ... })`、`getStorageFilesSnapshot(getDataDir(), ...)` | 当前 `getDataDir()` 作用域 |

运行形态补充：

- Electron：`electron/main.ts` 设置 `NIO_DATA_DIR = <userData>/data`；无会话时写 `data/`，有会话时为 `<userData>/profiles/<profile>/<vehicleId|default|account>`。
- Docker 会话：`apps/session/workspace.ts` 设置 `dataDir: '/data/data'`、`envFile: '/data/profiles/<profile>/config.env'`；`resolveVehicleDataDir` 取 `dirname('/data/data') = '/data'`，所以车辆目录在 `/data/profiles/<profile>/...`。会话密文 `/data/session.enc` 与密钥 `/keys/session.key` 是单账号存储，不按 profile 拆分目录，但 `SavedAccount.login.profile` 仍带 canonical profile。
- Docker 会话中的 `vehicleKey(login, login.vehicleId ?? 'account')` 与 `x-vehicle` 校验是 UI / 请求绑定的不透明键；在未选车时沿用 `'account'` 作为哈希输入，不构成新的落盘作用域值，也不得据此创建目录。
- `syncPublicData()`（`scripts/sync-public-data.ts`）仅在非 Electron / Docker 模式运行，源目录为 `getDataDir()`；无会话时 `getDataDir()` 与 `getAccountDir()` 相同。

## 4. Legacy `account` 文件夹映射与兼容规则

旧实现为 `path.join(dirname(base), "profiles", profile, vehicleId ?? "account")`。本次改为 canonical `default` 后：

- 旧用户已有 `profiles/<profile>/account/`：在 canonical `default/` 尚不存在时，`resolveVehicleDataDir` 继续返回 `account/`，读和写都留在原目录，保证升级后立即看到旧数据且不中断写入。
- 不自动改名：后台任务、启动流程、读取路径都不得把 `account/` 重命名为 `default/`。这样旧版本回退（Electron / Docker 旧二进制）仍能读到原目录。
- canonical `default/` 一旦存在就优先；此时 `account/` 原样保留，不自动合并、不自动删除。
- 选定车辆后（`vehicleId` 非空）始终使用 `profiles/<profile>/<vehicleId>`，不检查 `account/`。
- `account` 不是 canonical `vehicleId`：SQLite、API、新代码不得写入 `vehicle_id = 'account'`；`account` 只出现在 `LEGACY_VEHICLE_DIR` 的目录回退中。
- 账号级文件（`profiles/<profile>/` 下的签到、福利、卡片布局）在旧目录与 canonical 目录两种情况下位置一致，不受影响。
- 其他历史迁移不属于本规则：Electron 启动时从同级 `nio-dash-plus` 用户目录复制 `LEGACY_USER_DATA_FILES`（仅当目标 `config.env` 不存在、且未设 `NIO_SKIP_LEGACY_MIGRATION=1`）；SQLite 首次打开时若 `nio-mate.db` 不存在则复制 `nio-dash.db` 及 `-wal` / `-shm`（`scripts/analytics-store.ts#dbPath`）。

## 5. 禁止混用 `local` / `default` / `account`

1. 新写入一律先经 `canonicalScope()`；`local` 只用于没有 `profile`，`default` 只用于有 `profile` 但未选车，不能互相替代。
2. 禁止把 `account` 作为新的 `profile`、`vehicleId`、SQLite 列值、API scope 参数或备份键；`account` 只允许作为 `LEGACY_VEHICLE_DIR` 的文件目录回退。
3. 同一业务对象的文件路径与 SQLite 键必须由同一个 `activeSession()?.login` 推出；不得文件写 `profiles/<profile>/default` 而数据库写 `vehicle_id='account'`，也不得一个进程写 `default`、另一个写 `account`。
4. 不得同时读写两个候选目录（例如既读 `default/` 又读 `account/` 做合并）；`resolveVehicleDataDir` 必须返回唯一目录。
5. 空字符串、`undefined`、`null` 在入口处归一为 `local` / `default`；不得把空 scope 原样落盘。`analytics-store.ts` / `vehicle-log.ts` 的 `|| "local"` 只作为无会话 / CLI 调用的缺省兜底，有会话调用方应显式传 canonical 值。
6. `notifications` 目前没有 `profile` / `vehicle_id` 列，属于已记录的例外。不得在读取时猜测历史通知归属，也不得把“全局通知”伪装成某个 vehicle 的数据；若后续需要按作用域隔离，应新增列并单独设计回填。
7. Docker 会话的 `vehicleKey` 在未选车时使用 `'account'` 字符串参与哈希，仅用于前后端绑定校验，不得写回作用域字段或文件名。

## 6. 回填与迁移指引

当前 TypeScript 实现只做兼容读取（legacy `account` 回退），不做自动回填。需要一次性归一化时（后续 `migrate` 子命令或维护脚本）：

1. **先停写者**：确认 Electron / Docker / CLI 没有同时运行，等待进行中的车辆 / 换电 / 签到 / 福利 / 库存任务和 HTTP 写请求结束（单写者原则，见迁移计划 §1.3）。
2. **先备份**：导出 JSON 备份包，或停写者后完整复制 `data/`、`profiles/`、SQLite（含 `-wal` / `-shm` 或 `VACUUM INTO` 快照）、`config.env` 与会话 / key；记录旧版本号。不要把 `nio-session.enc` 与 `session.key` 分开保存。
3. **文件目录归一**：对每个 `profiles/<profile>/account/`：
   - 若 `profiles/<profile>/default/` 不存在：创建 `default/`，把 `account/` 内文件与子目录（含 `vehicle-photos/`）复制或移动过去，校验文件清单与大小后再决定是否归档 `account/`；不要留下两套同时被写入的目录。
   - 若 `default/` 与 `account/` 同时存在：不要静默覆盖。先比对冲突文件（`vehicle.json`、`history.json`、`change-ledger.json`、`power.json` 等），保留最新或人工裁决后再合并；冲突列表写入报告。
   - `account/` 是车辆目录下的文件集合；同 profile 的 `checkin*.json`、`welfare.json`、`card-layout.json` 留在 profile 目录，不随 `account/` 移动。
4. **SQLite 回填**：现有采集代码写 SQLite 时已使用 `profile` + `vehicleId ?? "default"`，正常数据不应有 `vehicle_id='account'` 行；仍应在升级前做干跑查询：
   - 查 `drives`、`positions`、`vehicle_snapshots`、`vehicle_daily`、`vehicle_states`、`software_updates`、`car_settings`、`energy_sessions`、`energy_samples`、`geofences`、`energy_backfill_state` 中 `vehicle_id = 'account'` 的行；
   - 属同一账号的行映射到该 profile 的 `vehicle_id = 'default'`，先检查主键 / 唯一键冲突（`vehicle_snapshots`、`positions`、`energy_sessions_order_no` 等），冲突需合并或保留最新；
   - 无登录 profile 的空值 / 缺省行映射到 `local`；`notifications` 保持全局不动，不猜测归属。
5. **验证与回退**：回填在事务或临时副本中完成，校验通过后再切换；保留迁移前备份与旧二进制，确保降级后旧数据仍可见。新增的升级测试必须同时包含 `local`、`default`、`account` 行与文件，验证规范化后历史仍可见（迁移计划 §8.4）。
6. **后续 Rust**：`nio-core` / `nio-store` 必须复用 `canonicalScope` 的规则与常量，不得再引入 `account` 目录；回填命令应幂等，并能对真实脱敏库干跑。

## 7. 测试覆盖

`scripts/scope.test.ts`（本次新增）：

- `canonicalScope`：无 login、`null`、空对象、空字符串、仅 `profile`、仅 `vehicleId`、显式 `local` / `default`、完整 scope。
- `vehicleDirName`：真实 `vehicleId`、`default`、缺失 / `null` / 空字符串。
- `resolveVehicleDataDir`：无 login 保持 base、仅 `vehicleId` 走 `profiles/local/<vehicleId>`、仅 `profile` 走 `profiles/<profile>/default`。
- `paths.ts` + 假活动会话（`setDesktopSession` + `NioSession.restore`）：
  - 无会话 / 未登录会话：base 目录及账号级文件不变；
  - 有 `vehicleId`：`profiles/<profile>/<vehicleId>`，账号级文件落在 `profiles/<profile>/`；
  - 无 `vehicleId`：canonical `profiles/<profile>/default`；
  - legacy `account` 回退：`default` 不存在时读写都走 `account`，不创建 / 不重命名；`default` 出现后 canonical 优先，`account` 保留；回退只对拥有 `account/` 的 profile 生效；
  - 选车时忽略同 profile 的 legacy `account`；
  - 隔离：同 profile 不同车辆目录互相隔离，同 profile 账号级签到共享，不同 profile 的车辆与账号级文件互不可见。

相关既有覆盖：

- `scripts/fetch-checkin.test.ts`：桌面 API 多车共享登录、切换车辆 / 切换账号后的数据隔离（`getDataDir()` 变化、账号级签到仍共享、换账号后签到隔离）。
- `scripts/fetch-vehicle.test.ts`：车辆级车况写入与 SQLite / 补能作用域（`activeScope()`）。
- `scripts/app-server.test.ts`：无会话时 `/api/analytics` 使用 `profile: "local"`、`/api/drives` 等空结果。
- 本次验证命令：`node --import tsx --test scripts/scope.test.ts scripts/fetch-checkin.test.ts scripts/app-server.test.ts scripts/fetch-vehicle.test.ts` 与 `npm run typecheck`。

已知缺口（Phase 1 后续）：legacy `account` → `default` 的一次性迁移脚本尚未实现与测试；Rust 侧作用域一致性与真实脱敏库回填干跑待在影子比对阶段补齐；`notifications` 的按 scope 归属尚未建模。
