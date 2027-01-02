# SQLite 存储契约（schema v1）

> 状态：**已冻结**（`PRAGMA user_version = 1`）。
> 权威实现：scripts/analytics-store.ts（连接、DDL、版本、签到 / 订单 / 快照 / 通知 / 保留策略）、scripts/vehicle-log.ts（位置与派生日志、设置）、scripts/energy-log.ts（补能会话、采样、围栏、费用、回填）、scripts/scope.ts（canonical 作用域键）。
> 精确 DDL：docs/contracts/sqlite.ddl.sql（与 scripts/analytics-store.ts 中 open() 的 DDL 逐行一致，由 scripts/sqlite-contract.test.ts 校验）。
> 任何 schema 或存储语义变更都必须遵循第 2.3 节版本策略。

## 1. 文件、连接与 pragma

### 1.1 数据库路径与降级

- 路径：`$NIO_DATA_DIR/nio-mate.db`；未设置 `NIO_DATA_DIR` 时为 `<NIO_PROJECT_ROOT ?? process.cwd()>/data/nio-mate.db`（`dbPath()`）。
- 旧库迁移：仅当目标 `nio-mate.db` 不存在且同目录存在 `nio-dash.db` 时，先把 `nio-dash.db` 复制为 `nio-mate.db`；若存在 `-wal` / `-shm` 侧车文件也一并复制。复制异常被忽略，随后继续使用 `nio-mate.db`。旧文件本身不被修改。
- 驱动：通过 `process.getBuiltinModule("node:sqlite")` 使用 Node 22+ 内置 `node:sqlite`，无第三方依赖。
- 降级：找不到 `node:sqlite`、建目录 / 打开 / 初始化失败时，`open()` 返回 `null`；读接口返回各自的兜底值，写接口静默跳过，不影响采集与同步主流程。除首次打开外，运行期错误由 `withDb` / `query` 吞掉并以 `[analytics-store] <key>: <message>` 形式 `warnOnce`。
- 连接复用：进程内按文件路径缓存单个连接；路径变化时关闭旧连接并重新打开。每次新开连接都会 `mkdir -p` 父目录并执行下面完整的 pragma + DDL + 版本检查流程。

### 1.2 冻结的连接 pragma

`open()` 在打开数据库后、执行 DDL 前执行：

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
```

| pragma | 冻结值 | 作用域 | 说明 |
|---|---|---|---|
| `journal_mode` | `WAL` | 持久化在数据库文件 | 生成 `nio-mate.db-wal` / `-shm`；新连接观测到 `wal` |
| `synchronous` | `NORMAL` | 连接级 | 与 WAL 配合的冻结持久性档位 |
| `foreign_keys` | `ON` | 连接级 | v1 DDL 未声明任何 `FOREIGN KEY`，引用完整性由应用代码维护；为该 pragma 预留 |
| `busy_timeout` | `5000`（毫秒） | 连接级 | 写锁争用时最多等待 5s；可观测：另一连接持锁时本连接写入会等待锁释放而非立即失败 |

### 1.3 WAL / checkpoint 说明

- v1 没有显式 `wal_checkpoint` 调用或后台 checkpoint 任务，沿用 SQLite 默认 auto-checkpoint 与最后一个连接正常关闭时的 checkpoint。
- 连接在进程生命周期内缓存复用，运行期间 `-wal` 可能保留未合并内容；备份 / 复制数据库时必须在停写者后连同 `-wal` / `-shm` 一起复制，或使用 SQLite backup 能力。旧库复制路径（`nio-dash.db` → `nio-mate.db`）已按此处理。
- 多语句写操作使用显式事务与回滚：`pruneVehicleSnapshots`、`recomputeEnergyCosts`、`syncEnergyFromPositionsTx`、`syncSwapOrdersTx`（每张换电订单使用 `SAVEPOINT energy_swap_order`，单条订单失败只回滚该订单）。`recordVehicleLog` / `rebuildDerived` 未包显式事务。
- 任何手动 checkpoint、WAL 大小上限或后台清理策略都需要新的 ADR。

## 2. schema 版本、迁移与版本策略

### 2.1 版本常量与 `open()` 顺序

当前版本常量：scripts/analytics-store.ts 中 `SCHEMA_VERSION = 1`，持久化在 `PRAGMA user_version`（数据库文件头，无额外迁移表）。

`open()` 按以下顺序执行：

1. `mkdirSync(dirname(file), { recursive: true })` 并打开 `DatabaseSync(file)`；
2. 执行第 1.2 节全部连接 pragma；
3. 执行 docs/contracts/sqlite.ddl.sql 中的全部 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS`（21 张表、8 个显式索引）；
4. 读取 `PRAGMA user_version`：
   - 值为 `0`：执行 `PRAGMA user_version = 1`（v0 → v1 的建表 / 校验 + 版本戳）；
   - 值为 `1`：无操作；
   - 值大于 `1`：**绝不降级**，保留新版本号，并以 `warnOnce("schema-version", ...)` 告警一次，随后继续使用当前连接；
5. 缓存连接并返回。

### 2.2 迁移矩阵（幂等）

| 起点 | 行为 | 结果 |
|---|---|---|
| 空库（全新 `nio-mate.db`） | 执行完整 DDL 建表 / 建索引，`user_version` 由 0 置 1 | 18 表 + 8 索引，版本 1 |
| 已有 v0 `nio-mate.db`（`user_version = 0`，可能只含部分旧表 / 旧行） | 执行 `CREATE ... IF NOT EXISTS` 补齐缺失表与索引；已存在的表与行保持不变（不 `ALTER`、不重写）；随后置版本 1 | 历史行保留，缺失对象补齐，版本 1；重复打开保持 1 且数据不变 |
| 旧 `nio-dash.db` | 目标 `nio-mate.db` 不存在时由 `dbPath()` 复制（含 `-wal` / `-shm`），再走 v0 → v1 的 DDL + 版本戳流程 | 生成 `nio-mate.db`，版本 1；`nio-dash.db` 原样保留为 v0 |
| 已是 v1 | `IF NOT EXISTS` DDL 无副作用；`user_version` 保持 1 | 无变更 |
| 高于 v1（新版本库） | 仍先执行 `IF NOT EXISTS` DDL，再读到 `user_version > 1`；不降级、不改版本号，仅 `warnOnce` | 新版本号保留；旧版 TS 继续运行（兼容性仅限旧代码能忽略的增量列，见 2.3） |

v0 → v1 的假设：v0 已有表的结构与 v1 对应表兼容；该步骤不补列、不改列、不做数据回填。所有步骤可重复执行；同一个库多次打开不会重复写版本戳或丢失数据。`notifications` 的 `AUTOINCREMENT` 会产生 SQLite 内部表 `sqlite_sequence`，不属于冻结的 18 张业务表。

### 2.3 版本策略

**任何** schema 变更——新增 / 删除表、列、索引、约束，或改变列类型、可空性、默认值、存储语义——都必须同时满足：

1. 先有 ADR，说明变更、兼容策略（旧 TS / 新 Rust 读写方）与回滚方案；
2. 递增 `SCHEMA_VERSION` 并在 `open()` 中为每个旧版本补充幂等迁移步骤（`user_version = N` → `N+1`），不得覆盖或降级更高版本；
3. 更新影子比对测试 / 黄金样例，以及 scripts/sqlite-contract.test.ts；
4. 同步更新 docs/contracts/sqlite.md 与 docs/contracts/sqlite.ddl.sql（新增版本 DDL 或迁移脚本）。

v1 冻结后禁止直接改写本文件对应的建表 DDL。对“旧 TS 读新库”的兼容仅依赖：写语句显式列出列名、读映射忽略 `SELECT *` 的未知列；新增 `NOT NULL` 列必须带默认值或按版本隔离写入。该兼容不是契约保证，仍需 ADR。

## 3. 作用域（canonical scope）

SQLite 行作用域由两个规范键决定（scripts/scope.ts）：

- `profile`：当前活动会话的 profile，缺省或空字符串回落为 `LOCAL_PROFILE = "local"`；
- `vehicle_id`：当前会话选定的 vehicleId，缺省或空字符串回落为 `DEFAULT_VEHICLE = "default"`。

`canonicalScope(login)` 返回 `{ profile: login?.profile || "local", vehicleId: login?.vehicleId || "default" }`。现有服务端与采集调用点（scripts/app-server.ts `currentProfileName()` 与当前 vehicleId 回退、scripts/fetch-vehicle.ts、scripts/fetch-change.ts、scripts/fetch-checkin.ts 等）按同一规则取值（空字符串同样回落）。`LEGACY_VEHICLE_DIR = "account"` 只用于旧文件目录 `profiles/<profile>/account` 的兼容读取，**不得**写入 SQLite 的 `vehicle_id` 列。

| 作用域形态 | 表 |
|---|---|
| 仅 `profile` | `checkin_records`、`orders` |
| `profile` + `vehicle_id` | `vehicle_snapshots`、`vehicle_daily`、`positions`、`drives`、`vehicle_states`、`software_updates`、`car_settings`、`energy_sessions`、`energy_samples`、`geofences`、`vehicle_documents`、`energy_backfill_state` |
| 全局（无作用域列） | `notifications`、`global_settings` |

补充规则：

- 派生日志 / 会话 ID 内嵌 `profile` 与 `vehicleId`（见各表语义），`UNIQUE` 约束同样按作用域隔离。
- 补能查询与 CRUD（会话、采样、围栏、费用覆写、行程详情）都同时按 `profile` 与 `vehicle_id` 过滤；跨作用域不可见、不可改。
- `orders` 按 `profile` 归属，没有 `vehicle_id`；`energy_backfill_state` 的 orders 指纹也按 `profile` 全量统计（见 4.15）。
- `notifications` 在 v1 是全局表，无 `profile` / `vehicle_id`；`analyticsSummary` 的通知计数不按 profile 过滤。为其增加作用域列属于 schema 变更，必须走 ADR + 版本递增。

## 4. 表清单（21 张）

以下列顺序与 docs/contracts/sqlite.ddl.sql 完全一致；“可空”表示未声明 `NOT NULL` 且无默认值。所有时间戳除特别注明外均为 epoch 毫秒整数。

| 表 | 用途 | 主键 / 唯一约束 | 显式索引 |
|---|---|---|---|
| `checkin_records` | 每日签到历史镜像 | PK (`profile`, `day`) | 无 |
| `orders` | 服务 / 换电订单 JSON 镜像 | PK (`profile`, `order_no`) | 无 |
| `vehicle_snapshots` | 车辆快照原始采样 | PK (`profile`, `vehicle_id`, `sampled_at`) | 无 |
| `vehicle_daily` | 90 天前快照的每日聚合 | PK (`profile`, `vehicle_id`, `day`) | 无 |
| `notifications` | 已发送通知记录（全局） | PK (`id`, AUTOINCREMENT) | 无 |
| `positions` | 车辆遥测原始采样 | PK (`profile`, `vehicle_id`, `sampled_at`) | 无 |
| `drives` | 由 `positions` 派生的行程 | PK (`id`)；UNIQUE (`profile`, `vehicle_id`, `start_at`) | `drives_scope_time` (`profile`, `vehicle_id`, `start_at`) |
| `vehicle_states` | 由 `positions` 派生的状态段 | PK (`id`) | `vehicle_states_scope_time` (`profile`, `vehicle_id`, `start_at`) |
| `software_updates` | 由 `positions` 派生的软件版本段 | PK (`id`) | `software_updates_scope_time` (`profile`, `vehicle_id`, `start_at`) |
| `car_settings` | 单车设置 JSON | PK (`profile`, `vehicle_id`) | 无 |
| `global_settings` | 全局设置键值 JSON；`dispatch` 为车辆调度的设置，`release_notes` 为车主保存的软件更新内容，`release_announcements` 为自动读取的官方公告（`note` 为 `null` 表示没有找到），都以版本名称为键；`fuel_prices` 为各省 95 号油价 `{ nextCheckAt, prices }`，`prices` 以省份、生效日期为键。这四项的值是对象，其余的值是文本 | PK (`key`) | 无 |
| `energy_sessions` | 充电 / 换电补能会话 | PK (`id`)；部分唯一索引 `energy_sessions_order_no` | `energy_sessions_scope_time`、`energy_sessions_scope_kind_time`、`energy_sessions_order_no` |
| `energy_samples` | 补能会话采样 | PK (`session_id`, `sampled_at`) | `energy_samples_scope_time` (`profile`, `vehicle_id`, `sampled_at`) |
| `geofences` | 计费地理围栏 | PK (`id`) | `geofences_scope_name` (`profile`, `vehicle_id`, `name`) |
| `geofence_rules` | 围栏的分时电价与停车规则 | PK (`geofence_id`) | — |
| `drive_labels` | 手动设置的行程分类与备注 | PK (`drive_id`) | — |
| `drive_rules` | 行程自动分类规则 | PK (`profile`, `vehicle_id`) | — |
| `vehicle_documents` | 车主为一辆车填写的内容，每项一份 JSON：`parking_spot`（车位）、`journeys`（旅途）、`fixed_costs`（提车日期、固定支出与用来对比的油车）、`battery_rent`、`battery_rent_onvo` 和 `battery_rent_firefly`（蔚来、乐道和萤火虫的电池租金账单，属于整个账号，车辆为 `default`）、`place_names`（后台查询到的，以及车主在「地点与足迹」查过的停车地点名称）、`swap_stations`（换电站的位置，WGS-84；`manual` 为车主标的，没有坐标表示蔚来充电地图没有收录，30 天后再查）、`nio_perk`（读不到 `swap_perks` 时用的，蔚来 APP「服务和权益」里按次数计算的加电权益：名称、总次数、已用次数、起止日期，读到和查询的时间）、`swap_payments`（按订单号缓存新增电量、实付、抵扣方式、查询时间和次数，旧记录补读一次详情，属于整个账号，车辆为 `default`）、`swap_perk_reminder`（这块电池提醒过没有、上次为提醒刷新订单的时间）、`swap_perks`（「我的权益」里的免费换电和异地加电：名称、总次数、已用次数和这一期的起止日，读到和查询的时间，要不要重读，以及到期前已经提醒过的「末日 名称」）、`swap_readings`（换电前后的电量和度数、每天的里程和耗电，以及各月的换电次数、充电次数和充电度数 `counted`，来自蔚来的行程记录和月报，不含位置；没有读到的记下查询时间。旧版存的月份没有 `counted`，会重读一次；`refusedMonths` 为不给看月报的月份和时间）、`trip_months`（各月的行程列表是什么时候读的，哪些月份什么时候不给看（`refused`），最早那个版本的安装时间，以及以前的记录是什么时候全部读完的）、`measured_capacity`（按蔚来的读数算出的满电度数，`[[从什么时候起, 度数]]`，旧的在前）、`releases`（软件版本的名称和发布时间；`name` 为 `null` 表示蔚来没有查到，一天后再查）、`charge_costs`（车主为推算的充电填写的费用和备注，按 `nio-` 加前一段行程的编号）、`assisted_driving`（蔚来统计的辅助驾驶用量、连续打卡和里程碑）、`assisted_today`（当天开过车有没有用 NOP+、提醒过没有）、`drive_joins`（合并的行程：后一段的开始时间，重算 `drives` 时应用）、`companion`（这辆车在账号里时的品牌、名字、车型和图片地址，从哪天起不在账号里，以及车主另起的名字、是否隐藏，见 [ADR 0039](../adr/0039-old-companions.md)）、`raw_snapshots/YYYY-MM-DD`（离开 `vehicle_snapshots` 的原始车况，每天一份，gzip 后的 Base64，见第 6 节） | PK (`profile`, `vehicle_id`, `name`) | 无 |
| `trip_energy` | 蔚来的行程记录，包括本应用安装以前的：起止时间、里程，`reading` 为耗电、回收、急加速等次数和各档车速的里程与度数，以及爬升和海拔（JSON，字段见 http-api.md 的 `/api/trip-energy`），`start` / `end` 为起止时的电量和剩余度数 `{ soc, kwh }`，`odometer` 为开始时的里程表读数，`legs` 为在蔚来 APP 里合并过的行程拆成的几段 `{ startAt, endAt, km, kwh, start, end, from, to }`（见 ADR 0045；空数组表示没有合并过；`from` / `to` 为蔚来给的地名，没有时省略），`legsFrom` 为这几段的来源，`originals` 或 `stops`（没有这一项表示还没有看过，或是早先版本拆的，启动时补上）。`route` 为起终点坐标 `start` / `end`、地址 `from` / `to` 和压缩的轨迹 `line`（WGS-84，见 ADR 0025），以及每个点的车速、功率和辅助驾驶状态 `pace`、海拔 `heights`（写法与 `line` 相同，见 ADR 0034；没有 `pace` 的会再打开一次，空字符串表示蔚来没有），为空表示还没有读，`null`（JSON）表示蔚来没有。`read_at` 为空表示还没有打开；`reading` 里没有 `start` 表示是早先版本读的，会再打开一次；有 `read_at` 而没有 `reading` 表示蔚来已经没有这段。`outside_temp` 为当地天气的气温（°C，见 ADR 0032），为空表示还没有查到 | PK (`profile`, `vehicle_id`, `trip_id`) | 无 |
| `energy_backfill_state` | 零会话 scope 的回填指纹 | PK (`profile`, `vehicle_id`) | 无 |
| `record_keepers` | 每辆车的记录存在哪里：`profile` 为存放记录的账号，`account` 为车现在或最后所在的账号，见 [ADR 0046](../adr/0046-records-follow-the-car.md)。只新增一张表，旧版会忽略它，所以版本号不变 | PK (`vehicle_id`) | 无 |

### 4.1 `checkin_records`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `day` | TEXT | NOT NULL, PK | 本地自然日 `YYYY-MM-DD`（`localDayKey()`，系统本地时区） |
| 3 | `checked_in` | INTEGER | NOT NULL | 0 / 1 布尔值 |
| 4 | `continuous_days` | INTEGER | 可空 | 连续签到天数 |
| 5 | `source` | TEXT | 可空 | 例如 `checkin_api` / `checkin_submit` / `vehicle_widget`；`welfare_calendar` 来自蔚来签到日历 |
| 6 | `at` | INTEGER | 可空 | 写入时刻 epoch ms |

语义：`recordCheckinHistory` 将 `profile` 缺省为 `"local"`，`checked_in = checkedIn ? 1 : 0`；`ON CONFLICT(profile, day)` 更新 `checked_in`、`continuous_days`、`source`、`at`，即每 profile 每天一行。`readCheckinHistory(profileName = "local", limit = 400)` 按 `day DESC LIMIT` 后反转为升序；空值回落到 `continuousDays = 0`、`source = ""`、`at = 0`。福利检查每次用蔚来签到日历补齐最近两周（`record_checkin_calendar`，不写 `checkin-history.json`）：只新增缺少的日期，或把漏签改成已签（补签后），不改已签到的记录；今天只在已签到时写入，`continuous_days` 为 0。`analyticsSummary` 统计该 profile 的总天数、`checked_in = 1` 天数与 `MAX(day)`。

### 4.2 `orders`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `order_no` | TEXT | NOT NULL, PK | 订单号 |
| 3 | `created_at` | INTEGER | 可空 | 来自 `order.createTime ?? null`，按原值存储，不做秒 / 毫秒换算 |
| 4 | `json` | TEXT | NOT NULL | 完整订单对象的 `JSON.stringify` |
| 5 | `updated_at` | INTEGER | 可空 | 写入时的 `Date.now()` |

语义：`recordOrdersToDb(orders, profileName?)` 缺省 profile 为 `"local"`，跳过 `!order.orderNo` 的条目，按 `(profile, order_no)` upsert 并更新 `created_at` / `json` / `updated_at`。`readRecentOrders(profileName = "local", limit = 500)` 按 `created_at DESC LIMIT` 读取并 `JSON.parse(json)`，损坏 JSON 行被跳过。补能换电同步（`syncSwapOrdersFromDb` / `ensureEnergyBackfilled`）从本表按 profile 读取 JSON，仅处理 `orderType === "pe_shaman_change"` 的订单；`energy_backfill_state` 的 orders 指纹为 `COUNT(*)` 与 `MAX(updated_at)`（按 profile，不限车辆）。本表无 `vehicle_id`。

### 4.3 `vehicle_snapshots`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `vehicle_id` | TEXT | NOT NULL, PK | canonical vehicle_id |
| 3 | `sampled_at` | INTEGER | NOT NULL, PK | 快照时间 epoch ms |
| 4 | `soc` | REAL | 可空 | 电量百分比 |
| 5 | `range_km` | REAL | 可空 | 标准续航 km |
| 6 | `mileage` | REAL | 可空 | 总里程 |
| 7 | `json` | TEXT | 可空 | 可选的原始快照 JSON（`recordVehicleSnapshot` 的 `raw` 存在时写入） |

语义：`recordVehicleSnapshot` 将 `profile` 缺省为 `"local"`，以 `INSERT OR REPLACE` 按 `(profile, vehicle_id, sampled_at)` 覆盖写入；`soc` / `range` / `mileage` 缺失存 `NULL`。`analyticsSummary` 的 `snapshots` 计数只按 `profile` 过滤（不限车辆），`latestSnapshotAt = MAX(sampled_at)`。保留策略见第 6 节。

### 4.4 `vehicle_daily`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `vehicle_id` | TEXT | NOT NULL, PK | canonical vehicle_id |
| 3 | `day` | TEXT | NOT NULL, PK | 本地自然日 `YYYY-MM-DD`（`localDayKey()`） |
| 4 | `samples` | INTEGER | NOT NULL | 该自然日参与聚合的原始行数 |
| 5 | `soc_min` | REAL | 可空 | 有限 `soc` 最小值；无有效 `soc` 时为 NULL |
| 6 | `soc_max` | REAL | 可空 | 有限 `soc` 最大值；无有效 `soc` 时为 NULL |
| 7 | `soc_avg` | REAL | 可空 | 有限 `soc` 的算术平均；无有效 `soc` 时为 NULL |
| 8 | `range_min` | REAL | 可空 | 有限 `range_km` 最小值 |
| 9 | `range_max` | REAL | 可空 | 有限 `range_km` 最大值 |
| 10 | `mileage_max` | REAL | 可空 | 有限 `mileage` 最大值 |

语义：仅由 `pruneVehicleSnapshots` 对超过 90 天的 `vehicle_snapshots` 聚合写入；按 `(profile, vehicle_id, day)` `INSERT OR REPLACE`，重复聚合同一天会覆盖旧聚合值。详细算法见第 6 节。

### 4.5 `notifications`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `id` | INTEGER | PRIMARY KEY AUTOINCREMENT | 自增主键（同时产生内部表 `sqlite_sequence`） |
| 2 | `at` | INTEGER | 可空 | `Date.now()` |
| 3 | `tag` | TEXT | 可空 | 通知来源标签（如 `checkin`、`nio`） |
| 4 | `title` | TEXT | 可空 | 标题 |
| 5 | `body` | TEXT | 可空 | 正文 |

语义：`recordNotificationToDb(tag, title, body)` 仅写入 `at = Date.now()`、`tag`、`title`、`body`；scripts/notify.ts 在 Webhook 响应 `response.ok` 后调用。**全局表**：无 `profile`、无 `vehicle_id`，v1 有意保持全局；`analyticsSummary` 直接 `COUNT(*)` 全表。没有清理策略，也没有按作用域区分的读取接口。

### 4.6 `positions`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `vehicle_id` | TEXT | NOT NULL, PK | canonical vehicle_id |
| 3 | `sampled_at` | INTEGER | NOT NULL, PK | 采样时间 epoch ms |
| 4 | `lat` | REAL | 可空 | 纬度 |
| 5 | `lng` | REAL | 可空 | 经度 |
| 6 | `soc` | REAL | 可空 | 电量百分比 |
| 7 | `range_km` | REAL | 可空 | 标准续航 km |
| 8 | `actual_range_km` | REAL | 可空 | 实际续航 km（驱动与补能逻辑基本不消费，仅保留原始值） |
| 9 | `mileage` | REAL | 可空 | 总里程 |
| 10 | `vehicle_state` | INTEGER | 可空 | NIO 原始车辆状态码 |
| 11 | `charge_state` | INTEGER | 可空 | NIO 原始充电状态码（`soc_status.charge_state`） |
| 12 | `charging_power_w` | REAL | 可空 | 充电功率 W（`soc_status.charging_power`） |
| 13 | `inside_temp` | REAL | 可空 | 车内温度 |
| 14 | `outside_temp` | REAL | 可空 | 车外温度 |
| 15 | `software_version` | TEXT | 可空 | 车上正在用的版本：平时是 `fota_status.current_version`，新版本还没装好时（`fota_status` 为 3、4、6、7）是 `last_version`；没有时为 NULL。以前写成下载中的版本的采样，启动时按 `vehicle_snapshots` 里还有的原始车况改正（`Store::correct_install_times`） |
| 16 | `details` | TEXT | 可空 | 没有单独列的读数，JSON：`defender`、`camping`、`pet`、`powerHold`、`climate`、`batteryHeating`、`lvFront`、`lvRear`（低压电瓶电量，%；启动时从还没删除的原始车况补录），对外放电时另有 `v2l`（`v2l_status`）、`v2lPower`、`v2lVoltage`、`v2lCurrent`、`v2lKwh`（前两项启动时也会补录），充电时另有 `voltage`、`current`、`chargerType`、`minutesLeft`；接口没有返回的键不写。旧库打开时自动补上该列，见 [ADR 0015](../adr/0015-sample-details.md) |

语义：

- `recordVehicleLog(pos)` 将 `profile` 缺省为 `"local"`，按 `(profile, vehicle_id, sampled_at)` `INSERT OR REPLACE` 写入本行，然后立即执行 `rebuildDerived(profile, vehicle_id)`：从该作用域全部 `positions`（按 `sampled_at ASC`）重建 `drives`、`vehicle_states`、`software_updates`（先 `DELETE` 该作用域的三张派生表再 `INSERT OR REPLACE`）。因此每次新采样都会全量重建该作用域的派生表，派生表不是增量更新。
- `stateOfPosition` 映射（优先级从高到低）：`vehicle_state = 4` → `swap`；否则 `charge_state = 1`，或 `vehicle_state = 3` 且（`charging_power_w > 0` 或没有 `charge_state`）→ `charging`；否则 `vehicle_state = 1` → `driving`；其余 → `parked`。
- `vehicle_state` 存的是 4 时才是换电：安装新软件和刚装完的几分钟蔚来也返回 4，写入时记为 2。以前写成 4 的，启动时按 `vehicle_snapshots` 里的原始车况改正；原始车况已经归档的，前后电量相差不到 3 个百分点、里程表没有变的也改正，没有填过花费和备注的临时换电随之删除（`Store::separate_upgrades_from_swaps`）。
- GPS 有效性（`isValidGps` / `validGpsPair`）：`lat`、`lng` 均非 NULL 且有限，并且 `Math.abs(lat) >= 0.01 || Math.abs(lng) >= 0.01`；`(0, 0)` 等近零坐标视为无效。
- 字段集合在 v1 冻结为现有列表（含 `charge_state`、`charging_power_w`），不保存速度、海拔、电压、电流、相数、充入电量等字段；`drives` 的速度由 GPS 位移与采样间隔估算。
- 本表在 v1 **没有自动清理**（见第 6 节）。

### 4.7 `drives`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `id` | TEXT | PRIMARY KEY | `drive:${profile}:${vehicleId}:${start_at}` |
| 2 | `profile` | TEXT | NOT NULL | canonical profile |
| 3 | `vehicle_id` | TEXT | NOT NULL | canonical vehicle_id |
| 4 | `start_at` | INTEGER | NOT NULL | 行程首个 driving 采样时间；行程 id 由它组成 |
| 5 | `end_at` | INTEGER | NOT NULL | 行程后第一个停车采样的时间；它晚于最后一个 driving 采样 15 分钟以上时取后者 |
| 6 | `start_lat` | REAL | 可空 | 首采样纬度（原值，可能为无效 GPS 坐标） |
| 7 | `start_lng` | REAL | 可空 | 首采样经度 |
| 8 | `end_lat` | REAL | 可空 | 末采样纬度 |
| 9 | `end_lng` | REAL | 可空 | 末采样经度 |
| 10 | `distance_km` | REAL | NOT NULL | 行程距离 km（2 位小数） |
| 11 | `duration_min` | INTEGER | NOT NULL | 时长分钟，最小 1 |
| 12 | `start_soc` | REAL | 可空 | 首采样 SOC |
| 13 | `end_soc` | REAL | 可空 | 末采样 SOC |
| 14 | `start_range_km` | REAL | 可空 | 首采样续航 km |
| 15 | `end_range_km` | REAL | 可空 | 末采样续航 km |
| 16 | `start_mileage` | REAL | 可空 | 首采样里程 |
| 17 | `end_mileage` | REAL | 可空 | 末采样里程 |
| 18 | `avg_speed_kmh` | REAL | 可空 | 平均速度 km/h（2 位小数；`duration_ms = 0` 时为 NULL） |
| 19 | `max_speed_kmh` | REAL | 可空 | 最大速度 km/h（1 位小数；无有效位移时为 NULL） |
| 20 | `energy_kwh` | REAL | 可空 | 估算耗电 kWh（2 位小数） |
| 21 | `outside_temp_avg` | REAL | 可空 | 行程内有限车外温度均值（1 位小数） |
| 22 | `inside_temp_avg` | REAL | 可空 | 行程内有限车内温度均值（1 位小数） |

索引：`drives_scope_time` ON `drives (profile, vehicle_id, start_at)`。表约束还包含 `UNIQUE (profile, vehicle_id, start_at)`。

行程切分与计算（`buildDrives(positions, usableKwh = DEFAULT_USABLE_KWH)`，`DEFAULT_USABLE_KWH = 75`）：

- 按 `ts` 升序排列；只有 `vehicleState === 1` 的连续采样进入当前行程（直接判断原始码，不用 `stateOfPosition`）；任何非 `vehicleState === 1` 的采样立即 flush 当前行程。
- 相邻 driving 采样间隔严格大于 `EDGE_GAP_MS = 2 * 60 * 60 * 1000`（7,200,000 ms，2 小时）时切分新行程；恰好 2 小时不切分。
- 起止边界取行程前后紧邻的非 driving 采样，规则见 [ADR 0018](../adr/0018-trips-from-odometer.md)：间隔不超过 2 小时，或里程表之差不超过 10 km；行程前的采样还要求里程表已经增加。没有这样的采样时取首尾 driving 采样。只有 1 个 driving 采样也可以成为行程。
- 电量和续航同样取自边界采样；边界一侧的电量显示中间补过能时，改用相邻的 driving 采样。
- 距离：仅在有效 GPS 点之间用 haversine 计算，地球半径 6,371,000 m；累加条件为 `meters === 0 || dist >= MIN_MOVE_METERS`（`MIN_MOVE_METERS = 80` m），即累计里程仍为 0 时当前段总是计入，此后每段位移 `>= 80` m 才累加；`distance_km` 取 `meters / 1000` 与里程表之差中较大的一个，保留 2 位小数。
- 行程接受条件：`distance_km >= 0.08`（源码字面量 `0.08` km，非命名常量）**或** 至少 2 个 driving 采样且 `durationMs > 0`（`end_at - start_at`）。
- `duration_min = Math.max(1, Math.round(durationMs / 60000))`。
- 耗电估算：仅当 `start.soc !== null && end.soc !== null && start.soc > end.soc` 时 `energy_kwh = round2(((start.soc - end.soc) / 100) * usableKwh)`，否则 NULL。`usableKwh` 取 `car_settings.usableKwh ?? DEFAULT_USABLE_KWH`（`rebuildDerived` 传入；缺省 75）。
- 最大速度：遍历有效 GPS 相邻点，`dt > 0` 时取 `(dist / dt) * 3600` 的最大值，保留 1 位小数；无正值时为 NULL。平均速度：`distance_km` 减去 `start_at` 之前和 `end_at` 之后的里程，再除以时长。最高速度不低于平均速度。只有 1 个 driving 采样时两者都为 NULL。
- 写入：`rebuildDerived` 每个作用域全量重建时 `INSERT OR REPLACE`。

### 4.8 `vehicle_states`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `id` | TEXT | PRIMARY KEY | `state:${profile}:${vehicleId}:${start_at}` |
| 2 | `profile` | TEXT | NOT NULL | canonical profile |
| 3 | `vehicle_id` | TEXT | NOT NULL | canonical vehicle_id |
| 4 | `state` | TEXT | NOT NULL | `driving` / `charging` / `parked` / `swap`（应用层取值，DDL 无 CHECK） |
| 5 | `start_at` | INTEGER | NOT NULL | 状态段起点（首个采样 ts） |
| 6 | `end_at` | INTEGER | 可空 | 状态段终点；见下 |

索引：`vehicle_states_scope_time` ON `vehicle_states (profile, vehicle_id, start_at)`。

语义：`buildStates` 对按 `ts` 排序的 `positions` 逐个调用 `stateOfPosition`；相邻相同状态合并为一段。同状态后续采样会把当前段 `end_at` 推进到该采样 ts；切换状态时旧段 `end_at` 设为新状态首采样 ts（边界时间共享），新段 `start_at = end_at = 切换采样 ts`。仅最后一段在只有起始一条采样、尚无后续同状态样本时 `end_at` 为 NULL。`rebuildDerived` 全量重建并 `INSERT OR REPLACE`。

### 4.9 `software_updates`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `id` | TEXT | PRIMARY KEY | `update:${profile}:${vehicleId}:${version}:${start_at}` |
| 2 | `profile` | TEXT | NOT NULL | canonical profile |
| 3 | `vehicle_id` | TEXT | NOT NULL | canonical vehicle_id |
| 4 | `version` | TEXT | NOT NULL | 去空白后的软件版本 |
| 5 | `start_at` | INTEGER | NOT NULL | 该版本装好后第一次采样的 ts；最早一条是开始记录的时间 |
| 6 | `end_at` | INTEGER | 可空 | 下一次版本变化的首采样 ts；最后一次变化未再变化时为 NULL |

索引：`software_updates_scope_time` ON `software_updates (profile, vehicle_id, start_at)`。

语义：`buildSoftwareUpdates` 按 `ts` 排序遍历；`softwareVersion?.trim() || null`，跳过空版本；仅当版本不同于 `lastVersion` 才新建记录（同一版本连续采样不产生新行）。出现新版本时把上一条记录的 `end_at` 设为出现新版本的采样 ts；最后一条保持 `end_at = NULL`。`rebuildDerived` 全量重建并 `INSERT OR REPLACE`。

### 4.10 `car_settings`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `vehicle_id` | TEXT | NOT NULL, PK | canonical vehicle_id |
| 3 | `settings` | TEXT | NOT NULL | `CarSettings` JSON 序列化文本 |
| 4 | `updated_at` | INTEGER | 可空 | 最后保存时间 epoch ms |

语义：`CarSettings` JSON 形状为 `{ "usableKwh": number | null, "capacityChanges": [{ "from": "YYYY-MM-DD", "usableKwh": number }], "lfpBattery": boolean, "preferredRange": "rated" | "ideal", "updatedAt": number | null }`；列 `updated_at` 与 JSON 内 `updatedAt` 同步为保存时的 `Date.now()`。`readCarSettings(profile, vehicleId)` 读取时：无行或 JSON 解析失败返回兜底 `{ usableKwh: null, lfpBattery: false, preferredRange: "rated", updatedAt: null }`；`usableKwh` 仅在值为 `number` 时保留，`lfpBattery = Boolean(...)`，`preferredRange` 仅 `"ideal"` 保留否则 `"rated"`，`updatedAt` 取列值。`saveCarSettings` 先读取合并 patch，再以 `ON CONFLICT(profile, vehicle_id)` 覆盖 `settings` 与 `updated_at`。补能 / 行程在 `usableKwh` 为有限正数时用作可用电池容量，否则使用 `DEFAULT_USABLE_KWH = 75`；`capacityChanges` 按日期升序保存，从该日（上海时区）0 点开始的行程和补能改用对应容量。两者任一变化时重算该车全部行程和补能电量。

电量换算成度数时，先用 `measured_capacity`；只有它最早的读数之前，才用这里填的 `usableKwh` 和 `capacityChanges`。

### 4.11 `global_settings`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `key` | TEXT | PRIMARY KEY | 设置键 |
| 2 | `value` | TEXT | NOT NULL | JSON 序列化值 |
| 3 | `updated_at` | INTEGER | 可空 | 保存时间 epoch ms |

语义：v1 键集合与默认值由 `GLOBAL_DEFAULTS` 固定：`unitOfLength: "km"`（类型域 `km` / `mi`）、`unitOfTemperature: "C"`（`C` / `F`）、`preferredRange: "rated"`（`rated` / `ideal`）、`themeMode: "system"`（`light` / `system` / `dark`）、`language: "zh"`（字符串）。`readGlobalSettings()` 从默认可变拷贝开始，读取全部行，仅当 `key` 存在于默认键集合时 `JSON.parse(value)` 覆盖；某个值 JSON 损坏会触发 `query` 兜底返回全默认值并 `warnOnce("read-global-settings")`。`saveGlobalSettings(patch)` 合并后把默认键集合内所有已定义值以相同 `updated_at = Date.now()` 逐行 upsert。无 profile / vehicle 作用域。

### 4.12 `energy_sessions`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `id` | TEXT | PRIMARY KEY | 会话 ID，规则见下 |
| 2 | `profile` | TEXT | NOT NULL | canonical profile |
| 3 | `vehicle_id` | TEXT | NOT NULL | canonical vehicle_id |
| 4 | `kind` | TEXT | NOT NULL, CHECK IN (`charge`, `swap`) | 补能类型 |
| 5 | `source` | TEXT | NOT NULL, CHECK IN (`positions`, `swap_order`, `merged`) | 会话来源 |
| 6 | `start_at` | INTEGER | NOT NULL | 会话开始 epoch ms |
| 7 | `end_at` | INTEGER | 可空 | 会话结束 epoch ms |
| 8 | `duration_min` | INTEGER | 可空 | 时长分钟，规则见下 |
| 9 | `start_soc` | REAL | 可空 | 起始 SOC |
| 10 | `end_soc` | REAL | 可空 | 结束 SOC |
| 11 | `start_range_km` | REAL | 可空 | 起始续航 km |
| 12 | `end_range_km` | REAL | 可空 | 结束续航 km |
| 13 | `start_mileage` | REAL | 可空 | 起始里程 |
| 14 | `end_mileage` | REAL | 可空 | 结束里程 |
| 15 | `energy_kwh` | REAL | 可空 | 估算补能量 kWh（2 位小数） |
| 16 | `energy_source` | TEXT | 可空, CHECK IN (`soc_delta`, `power_service`, `none`) | 能量估算来源 |
| 17 | `max_power_w` | REAL | 可空 | 充电最大功率 W（仅 charge 计算） |
| 18 | `station_name` | TEXT | 可空 | 换电站简称；充电有订单时为订单里的充电站 |
| 19 | `address` | TEXT | 可空 | 换电站地址（仅换电订单路径） |
| 20 | `lat` | REAL | 可空 | 会话位置纬度 |
| 21 | `lng` | REAL | 可空 | 会话位置经度 |
| 22 | `geofence_id` | TEXT | 可空 | 命中的最近围栏 ID |
| 23 | `geofence_name` | TEXT | 可空 | 命中的围栏名称（快照） |
| 24 | `order_no` | TEXT | 可空 | 换电订单号，同一辆车不重复；充电为付过钱的充电订单号，几笔时用逗号隔开 |
| 25 | `order_cost` | REAL | 可空 | 来自订单的金额 |
| 26 | `geofence_cost` | REAL | 可空 | 按围栏费率计算的金额 |
| 27 | `manual_cost` | REAL | 可空 | 手动覆盖金额 |
| 28 | `cost` | REAL | 可空 | 当前生效费用 |
| 29 | `cost_source` | TEXT | NOT NULL DEFAULT `'none'`, CHECK IN (`none`, `order`, `geofence`, `manual`) | 当前费用来源 |
| 30 | `currency` | TEXT | NOT NULL DEFAULT `'CNY'` | 币种；代码始终写入 / 返回 `"CNY"` |
| 31 | `notes` | TEXT | 可空 | 备注（手动覆写或合并保留） |
| 32 | `confidence` | TEXT | NOT NULL DEFAULT `'high'`, CHECK IN (`high`, `medium`, `low`) | 置信度 |
| 33 | `created_at` | INTEGER | NOT NULL | 创建 epoch ms |
| 34 | `updated_at` | INTEGER | NOT NULL | 最近更新 epoch ms |

索引：

- `energy_sessions_scope_time` ON `energy_sessions (profile, vehicle_id, start_at)`；
- `energy_sessions_scope_kind_time` ON `energy_sessions (profile, vehicle_id, kind, start_at)`；
- `energy_sessions_order_no` **UNIQUE** ON `energy_sessions (profile, vehicle_id, order_no) WHERE order_no IS NOT NULL`（部分唯一索引，保证同一作用域每个订单号最多一行会话，没有订单的不受约束）。

ID 规则：

- 位置同步充电会话：`charge:${profile}:${vehicleId}:${segment.firstAt}`，`firstAt` 是第一个充电采样的时间，可能晚于 `start_at`；
- 位置同步临时换电会话：`swap:${profile}:${vehicleId}:pos:${segment.startAt}`；
- 换电订单会话：`swap:${profile}:${vehicleId}:${orderNo}`。

`source` 取值：`positions`（位置同步新建的充电 / 临时换电）、`swap_order`（订单同步新建或由临时会话合并而来）；`merged` 保留在 CHECK / 读取映射中，但当前实现不会写入该值（合并后的订单行仍为 `swap_order`）。`energy_source`：当前只写入 `soc_delta` 或 `none`；`power_service` 保留在 CHECK 中，未实现功率积分估算。`currency` 固定 `CNY`。

`order_no` 语义：临时换电在订单到达并匹配时转为订单行并删除临时行；充电会话对上了充电订单（`pe_shaman`）才有值，见 [ADR 0051](../adr/0051-charge-orders.md)。订单号来自订单 `orderNo.trim()`，空字符串订单被忽略。

`duration_min`：`durationMinOf(startAt, endAt)` 规则：`endAt` 为 NULL 或 `endAt <= startAt` 时为 NULL，否则 `max(1, ceil((endAt - startAt) / 60000))`。

分段、能量估算与同步：

- `buildEnergySegments(positions, usableKwh = DEFAULT_USABLE_KWH)`：过滤非有限 `ts` 后按 `ts` 稳定排序；逐个用 `stateOfPosition` 取状态，只有 `charging` / `swap` 进入分段，其余状态立即 flush；运行状态切换时 flush。同一运行内相邻采样间隔**严格大于**阈值时 flush：充电 `CHARGE_MAX_GAP_MS = 2 * 60 * 60 * 1000`（2 小时，恰好 2 小时不切分；里程表没变且电量上升时放宽到 `CHARGE_UNSEEN_GAP_MS`，12 小时），换电 `SWAP_MAX_GAP_MS = 30 * 60 * 1000`（30 分钟）。单采样也会形成一段。
- 充电段还计入紧邻的非充电采样，见 [ADR 0019](../adr/0019-charges-across-gaps.md)：里程表没变且电量上升时，`startSoc` / `endSoc` 取该采样，`startAt` / `endAt` 按充入的电量和当时的功率推算，不超出该采样的时间。两个采样之间有换电订单（从下单到完成，没有完成时间时按 10 分钟）时，中间增加的电量是换电带来的，不算充入，前后也不算同一次充电。
- 段字段：其余情况 `startAt` / `endAt` 为首末采样 ts；`startSoc` / `endSoc` 为运行内首个 / 最后一个有限 `soc`；`startRangeKm` / `endRangeKm`、`startMileage` / `endMileage` 同理取首个 / 最后一个有限值。`lat` / `lng` 取运行内第一个有效 GPS 对的坐标（`abs(lat) >= 0.01 || abs(lng) >= 0.01` 且有限），否则均为 NULL。
- 能量估算：仅当 `startSoc`、`endSoc` 均有限且 `endSoc > startSoc` 时 `energy_kwh = round2(((endSoc - startSoc) / 100) * usableKwh)`、`energy_source = "soc_delta"`；否则 `energy_kwh = NULL`、`energy_source = "none"`。**不做功率积分**；`max_power_w` 仅对 charge 段取运行内最大正 `charging_power_w`，swap 段恒为 NULL。`usableKwh` 优先 `car_settings.usableKwh`（有限且 `> 0`），否则 75。
- 置信度：
  - charge 段：采样数 `<= 1` → `low`；`== 2` → 有 SOC 上升（`endSoc > startSoc`）则 `medium` 否则 `low`；`>= 3` → 有 SOC 上升则 `high` 否则 `medium`。
  - 位置来源 swap 段：采样数 `>= 2` → `medium`，否则 `low`。
  - 订单换电：`swapConfidence(hasFinish, hasSocBracket)` —— 二者皆有 → `high`；仅其一 → `medium`；都无 → `low`。`hasFinish` 指订单解析出有效的 `finishAt`；`hasSocBracket` 指能量 / SOC 元组自洽（`energy_kwh !== null` 且 `endSoc > startSoc`）。位置遥测补全订单行时通过 `orderRowHasFinish` 还原是否存在下单结束时间，避免把仅来自遥测的 `end_at` 当成 `finishAt`；SOC 与能量必须整组替换，禁止逐字段跨来源拼接。
- `syncEnergyFromPositions(scope, { from? })`：不带 `from` 时读取该作用域全部 `positions`；带 `from` 时读取 `sampled_at >= from` 的行及 `from` 之前的一条前驱，若前驱处于 charging / swap，则继续向前回溯同状态且间隔不超过对应最大间隔的采样（避免跨 `from` 的会话被截断），并只发送 `endAt >= from` 的段。写入时：
  - 对 swap 段，先在订单型换电行（`kind = 'swap' AND order_no IS NOT NULL`）中按间隔 `<= SWAP_MATCH_GAP_MS = 10 * 60 * 1000` 匹配重叠订单（订单行缺 `end_at` 时按 `start_at + SWAP_DEFAULT_WINDOW_MS` 计算，`SWAP_DEFAULT_WINDOW_MS = 10 * 60 * 1000`）；选最小 gap，再按更小 `start_at`、更小 `id`。命中则只更新订单行的缺失位置 / 范围 / 里程与 SOC-能量整组、重算 confidence，并按 `sampled_at` 合并采样（同时间以遥测段为准）；不创建临时会话。
  - 其他段（所有 charge、未命中订单的 swap）按确定 ID upsert，`source = "positions"`，新建时 `station_name` / `address` / `order_no` 等为 NULL；保留既有 `manual_cost`、`notes`、`created_at` 和充电订单的号码、实付与站名；按段位置匹配围栏并计算 `geofence_cost`、`cost`、`cost_source`；重建该会话全部 `energy_samples`。任一写入发生（`touched`）后调用 `recomputeEnergyCosts(scope)`。

换电订单同步（`syncSwapOrders(orders, scope)` / `syncSwapOrdersFromDb(scope)`）：

- 订单合格条件：`orderType === "pe_shaman_change"`；`orderNo.trim()` 非空；`createTime` 可解析为 epoch（数字或数字字符串，`> 0`；`< 1e11` 视为秒并 `* 1000`）；状态未取消（`orderStatus` 为 `"255"` / `"900"` 或 `orderStatusName` 含 `取消` / `终止` 则排除）；且满足 `orderStatus` 为 `"100"` / `"1000"` 或 `orderStatusName` 含 `完成` / `已支付`。不合格订单计入 ignored。
- 结束时间：`extendInfo.order_finish_info.finish_time` 经同样 epoch 解析；若小于 `createAt` 视为 NULL。默认窗口 `SWAP_DEFAULT_WINDOW_MS = 10 * 60 * 1000`。
- 位置：地址经 `safeOrderLocation`（对损坏字段收窄为字符串）与 `orderLocation` 得到，`"—"` 或空串记为 NULL；`station_name = shortStationName(address) || null`。
- 订单价格：优先 `priceCash`（字符串去空白或数字，有限且 `>= 0`）；否则 `extendInfo.paymentInfo` 数组内有限 `amount` 之和（2 位小数）；否则 NULL；`0` 是有效价格。读到换电的实付（`swap_payments`）时用实付。没有读到而 `isRight` 为 `true`（用了车主权益）时，`priceCash` 是原价，实付为 0，`order_cost` 记为 `0`。
- 临时换电合并：候选为 `kind = 'swap' AND source = 'positions' AND order_no IS NULL`；区间间隔 `<= 10 分钟`，按重叠时长最大、gap 最小、`start_at` 最小、`id` 最小的顺序选一个。命中后新订单行 ID 为 `swap:${profile}:${vehicleId}:${orderNo}`，`start_at = createAt`，`end_at = finishAt ?? provisional.end_at ?? existing.end_at`；保留 / 继承 `manual_cost`、`notes`、位置、范围、里程等；SOC / 能量整组优先保留已有订单行的自洽元组，否则采用至少 2 个采样且自洽（有能量估算且 SOC 上升）的临时元组；否则取临时（或已有）SOC 并将 `energy_kwh` 置 NULL、`energy_source` 置 `none`。合并采样（按 `sampled_at`，同时间临时采样优先）；删除临时会话及其 `energy_samples`。`merged` 计数加一。
- 无临时换电时：`end_at = finishAt ?? existing.end_at`；在 `[createAt - SWAP_SOC_BRACKET_MS, (end_at ?? createAt + SWAP_DEFAULT_WINDOW_MS) + SWAP_SOC_BRACKET_MS]`（`SWAP_SOC_BRACKET_MS = 60 * 60 * 1000`）取位置样本：`before` 为 `ts <= createAt` 的最后一个点，`after` 为 `ts >= (end_at ?? createAt)` 的第一个点；若两者有限且 `afterSoc > beforeSoc`，则用二者计算 SOC 差额能量；否则沿用已有自洽元组，或保留 before/after SOC 但 `energy_kwh = NULL`、`energy_source = "none"`。位置从括号内有效 GPS 点选取：优先位于 `[createAt, end_at ?? createAt + 10min]` 或 `vehicle_state = 4` 的点，否则取最近点。采样窗口为 `[createAt - 5min, (end_at ?? createAt + 20min) + 5min]`。
- 归属车辆（2026-12-26 修正）：订单按自身的 `vehicleId` 归到对应车辆；没有该字段的订单归到当前车辆，还没选车时不生成补能记录（`default` 不是真实车辆）。早期版本把整个账号的订单都记在当时选中的车上，没选车时记在 `default` 下；读取补能数据时会自动移到正确的车辆，已有同一订单的只保留一条：保留手动费用与备注，清除来自错误车辆的电量、续航、位置和采样。
- 订单行始终 `source = "swap_order"`、`kind = "swap"`；`duration_min` 按 `createAt` 与 `end_at` 计算；按 `lat/lng` 匹配围栏并计算 `geofence_cost`；生效费用按第 4.12.1 节优先级；保留既有 `created_at`，更新 `updated_at`。单条订单写入使用 `SAVEPOINT energy_swap_order` 隔离，失败只回滚该订单。有 upsert 时调用 `recomputeEnergyCosts(scope)`。
- `syncSwapOrdersFromDb(scope)` 从 `orders` 表按 profile 读取所有 `orderType === "pe_shaman_change"` 的 JSON 并同步。

#### 4.12.1 费用与地理围栏规则

- 围栏匹配 `matchGeofence(fences, lat, lng)`：`lat` / `lng` 为 NULL、非有限或越界（`lat` 不在 `[-90, 90]`、`lng` 不在 `[-180, 180]`）返回 NULL；跳过坐标 / 半径非有限的围栏；用 haversine（R = 6,371,000 m）计算距离，`dist > radius_m` 不命中（`dist == radius_m` 命中）。选择顺序：距离最小 → `radius_m` 最小 → `id` 字典序最小。只匹配当前作用域围栏。
- 围栏计费 `calculateGeofenceCost(energyKwh, durationMin, fence)`：**加性**公式
  `round2(max(0, energyKwh) * cost_per_kwh + max(0, durationMin) * cost_per_minute + session_fee)`；
  `energyKwh` / `durationMin` 为 NULL 或非有限值按 0 处理，费率非有限按 0，结果 `Math.round(x * 100) / 100`。`session_fee` 每次会话加一次。示例：10 kWh、30 min、`cost_per_kwh=1.2`、`cost_per_minute=0.5`、`session_fee=2` → `12 + 15 + 2 = 29`。
- 没有价格的围栏不知道花费（2027-01-02 起）：三项费率都不大于 0、没有标记 `free`，也没有在补能开始那天已经生效的分时电价时，`geofence_cost` 为 NULL。标记了 `free` 时是 0；填了任何价格，保存时去掉 `free`。
- 生效费用优先级：`manual_cost !== null` → `cost = manual_cost`, `cost_source = "manual"`；否则 `order_cost !== null` → `order`；否则 `geofence_cost !== null` → `geofence`；否则 `cost = NULL`, `cost_source = "none"`。`0` 是非空值，会优先于低优先级来源。
- `recomputeEnergyCosts(scope)` 遍历该作用域全部 `energy_sessions`，按各自 `lat` / `lng` 重新匹配围栏，重算 `geofence_cost` 与生效费用，写回 `geofence_id`、`geofence_name`、`geofence_cost`、`cost`、`cost_source`、`updated_at`；`manual_cost`、`order_cost`、`notes` 等保留。触发点：围栏创建 / 更新 / 删除、位置同步 `touched`、换电订单同步 `upserted > 0`、`syncSwapOrdersFromDb` 有 upsert、`ensureEnergyBackfilled` 成功标记或有写入。
- 手动覆写 `overrideEnergyCost(scope, id, { cost, notes? })`：`cost` 必须是 `null` 或有限数字且 `0 <= cost <= 1e9`，否则抛出 `"费用必须是非负数字"`；`notes` 省略时保留原值，`null` 清空，字符串 trim 后 `<= 500` 字符（空串存 NULL），否则抛出 `"备注过长"`。写入 `manual_cost`、`notes` 并重新匹配围栏 / 计算 `geofence_cost` 与生效费用；`manual_cost = null` 时回落到 `order > geofence > none`。手动费用与备注在位置重同步（保留既有 `manual_cost` / `notes` / `created_at`）和临时换电→订单合并中延续，不会被 `recomputeEnergyCosts` 清除。
- 围栏 CRUD（`createGeofence` / `updateGeofence` / `deleteGeofence`，均按 `profile` + `vehicle_id` 隔离）：`id = "geo-<uuid>"`；输入校验失败抛 `"地理围栏参数无效"`——`name` trim 后 1–80 字符，`lat ∈ [-90, 90]`，`lng ∈ [-180, 180]`，`radiusM ∈ (0, 100000]`，`costPerKwh` / `costPerMinute` / `sessionFee` ∈ `[0, 100000]`（缺省 0），`notes` trim 后 `<= 500` 字符（空串存 NULL）；更新时先与现有值合并再校验；列表按 `created_at ASC, name ASC`。每次成功变更后调用 `recomputeEnergyCosts(scope)`，删除围栏会使会话回落到其他命中围栏或无围栏。
- 查询 / 汇总时，`listEnergySessions` 按 `profile + vehicle_id` 过滤，可按 `kind`、`from`（`start_at >= from`）、`to`（`start_at < to`）筛选，按 `start_at DESC, id ASC` 分页（`limit` 默认 100、限制在 1–500，`offset >= 0`）。补能历史、单条记录、改价返回和汇总按同车同一 `start_at` 读取换电档案。换电电量优先按账号和订单号匹配 `swap_payments` 的新增电量（`energySource = "order"`），缺少时取换电前后的行程剩余度数之差（`trips`），最后按上升至少 3 个百分点的采样 SOC 估算。SOC 独立取自行程或车况。单次换电保留订单的零或负数，月度和总补电量只累计正增量。以上读数只在查询时补入，`energy_sessions` 保留原始记录。`summarizeEnergy` 的月度桶用 `start_at + SHANGHAI_OFFSET_MS`（`SHANGHAI_OFFSET_MS = 8 * 3600 * 1000`，固定 UTC+8）的 `YYYY-MM` 分组，金额 / 能量四舍五入 2 位小数。`avgCostPerKwh` 取费用已知且电量大于 0 的充电和换电记录，用费用总和除以电量总和。免费换电按 0 元和实际补入的电量计入。没有符合条件的记录时均价为 `null`，币种固定 `"CNY"`。

### 4.13 `energy_samples`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `session_id` | TEXT | NOT NULL, PK | 所属 `energy_sessions.id`（无 FK 约束） |
| 2 | `profile` | TEXT | NOT NULL | canonical profile |
| 3 | `vehicle_id` | TEXT | NOT NULL | canonical vehicle_id |
| 4 | `sampled_at` | INTEGER | NOT NULL, PK | 采样时间 epoch ms |
| 5 | `charging_power_w` | REAL | 可空 | 采样充电功率 W |
| 6 | `soc` | REAL | 可空 | 采样 SOC |
| 7 | `range_km` | REAL | 可空 | 采样续航 km |
| 8 | `inside_temp` | REAL | 可空 | 车内温度 |
| 9 | `outside_temp` | REAL | 可空 | 车外温度 |

索引：`energy_samples_scope_time` ON `energy_samples (profile, vehicle_id, sampled_at)`。

语义：每个位置采样映射为一条采样（非有限数值转 NULL；不保存 `actual_range_km`）。`replaceSamples` 先按 `(session_id, profile, vehicle_id)` 删除该会话全部采样，再逐条 `INSERT OR REPLACE`；位置同步对 charge / 临时 swap 会话直接整体替换采样。订单与遥测合并时按 `sampled_at` 合并（同时间以传入的新采样为准），临时会话被订单会话吸收时先合并采样再删除临时会话及其采样。`session_id` 与 `(profile, vehicle_id)` 的对应关系由应用代码维护，无外键级联。`getEnergySession` 按 `sampled_at ASC` 返回会话采样。

### 4.14 `geofences`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `id` | TEXT | PRIMARY KEY | `geo-${randomUUID()}` |
| 2 | `profile` | TEXT | NOT NULL | canonical profile |
| 3 | `vehicle_id` | TEXT | NOT NULL | canonical vehicle_id |
| 4 | `name` | TEXT | NOT NULL | 围栏名称（trim 1–80 字符） |
| 5 | `lat` | REAL | NOT NULL | 中心纬度 `[-90, 90]` |
| 6 | `lng` | REAL | NOT NULL | 中心经度 `[-180, 180]` |
| 7 | `radius_m` | REAL | NOT NULL | 半径米 `(0, 100000]` |
| 8 | `cost_per_kwh` | REAL | NOT NULL DEFAULT 0 | 每 kWh 费率（0–100000） |
| 9 | `cost_per_minute` | REAL | NOT NULL DEFAULT 0 | 每分钟费率（0–100000） |
| 10 | `session_fee` | REAL | NOT NULL DEFAULT 0 | 每次会话固定费（0–100000） |
| 11 | `notes` | TEXT | 可空 | 备注（trim 后 `<= 500` 字符，空串存 NULL） |
| 12 | `created_at` | INTEGER | NOT NULL | 创建 epoch ms |
| 13 | `updated_at` | INTEGER | NOT NULL | 更新 epoch ms |

索引：`geofences_scope_name` ON `geofences (profile, vehicle_id, name)`。语义与校验见第 4.12.1 节；`cost_per_kwh` / `cost_per_minute` / `session_fee` 非空且默认 0。

### 4.14.1 `geofence_rules`

2026-12-26 新增。旧库在启动时由 `CREATE TABLE IF NOT EXISTS` 自动建表，`user_version` 不变；没有对应行的围栏按 `geofences` 的固定费率计费，旧版本程序会忽略该表。

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `geofence_id` | TEXT | PRIMARY KEY | 对应 `geofences.id`，围栏删除时一并删除 |
| 2 | `profile` | TEXT | NOT NULL | 账号 |
| 3 | `vehicle_id` | TEXT | NOT NULL | 车辆 |
| 4 | `tariffs` | TEXT | NOT NULL DEFAULT `'[]'` | 分时电价 JSON 数组，按生效日期升序 |
| 5 | `parking` | TEXT | 可空 | 停车规则 JSON；NULL 表示不计停车费 |
| 6 | `updated_at` | INTEGER | NOT NULL | 更新时间，毫秒 |
| 7 | `notify` | INTEGER | NOT NULL，默认 0 | 1 表示车辆到达或离开时提醒；旧库打开时自动补上该列 |
| 8 | `free` | INTEGER | NOT NULL，默认 0 | 1 表示在这里充电免费。2027-01-02 新增，旧库打开时自动补上，同时把没有价格的围栏里记成 0 的费用改为 NULL，见 [ADR 0063](../adr/0063-geofences-page.md) |

`tariffs` 每项为 `{ from?: "YYYY-MM-DD", costPerKwh, periods: [{ days: "all" | "weekday" | "weekend", start: "HH:MM", end: "HH:MM", costPerKwh }] }`。最多 50 版，每版最多 24 个时段，生效日期不能重复。

计价规则（`crates/nio-core/src/tariff.rs`）：按上海时间逐分钟取价，采用当天已生效的最新一版；命中第一个包含该时刻的时段，否则用该版 `costPerKwh`；早于所有版本时用围栏的 `cost_per_kwh`。`end` 早于 `start` 表示跨夜，工作日与周末按该时刻所在日期判断，不含法定节假日。电量按 `energy_samples` 中电量上升的区间分摊，没有可用采样时按时长平均。

`parking` 为 `{ freeMinutes, stepMinutes, stepPrice, entryFee, dailyCap, monthlyFee }`，缺省均为 0。停车费不落库，由 `crates/nio-core/src/parking.rs` 按位置记录计算：一次停留从停下后的第一条采样到下一条行驶采样，充电包含在内；没有采到行驶但位置移动超过 200 米时拆成两次，并标为估计值。超过免费时长后收取入场费和按单位取整的费用，单位费用每 24 小时不超过 `dailyCap`。设置月租后不再按次计费，每个有停留的自然月计一次。

### 4.14.2 `drive_labels` 与 `drive_rules`

2026-12-26 新增，同样由 `CREATE TABLE IF NOT EXISTS` 自动建表。

- `drive_labels(drive_id, profile, vehicle_id, category, note, updated_at)`：只存手动内容。`category` 为 NULL 表示交给规则，空字符串表示手动设为不分类。`drives` 每次采样都会重建，标签按行程 ID 单独保存。
- `drive_rules(profile, vehicle_id, rules, updated_at)`：`rules` 为 `[{ from, to, bothWays, category }]`，`from` / `to` 是围栏 ID，`null` 表示任意地点，最多 50 条，按顺序取第一条匹配的规则。
- 规则在读取行程时套用，不写入行程，因此对历史行程同样有效，也不会改动手动分类。起终点取行程前后停留的位置，没有停留记录时取行程首末坐标。

### 4.15 `energy_backfill_state`

| # | 列 | 类型 | 约束 | 说明 |
|---|---|---|---|---|
| 1 | `profile` | TEXT | NOT NULL, PK | canonical profile |
| 2 | `vehicle_id` | TEXT | NOT NULL, PK | canonical vehicle_id |
| 3 | `positions_count` | INTEGER | NOT NULL DEFAULT 0 | 该作用域 `positions` 行数 |
| 4 | `positions_max_at` | INTEGER | 可空 | 该作用域 `positions` 的 `MAX(sampled_at)` |
| 5 | `orders_count` | INTEGER | NOT NULL DEFAULT 0 | 该 **profile** 的 `orders` 行数 |
| 6 | `orders_max_updated` | INTEGER | 可空 | 该 **profile** 的 `orders` 的 `MAX(updated_at)` |
| 7 | `checked_at` | INTEGER | NOT NULL | 本次回填标记写入时间 `Date.now()` |

语义：`ensureEnergyBackfilled(scope)` 只在当前作用域 `energy_sessions` 行数为 0 时尝试回填，避免对已有会话重复全量扫描。指纹为四元组 `(positions_count, positions_max_at, orders_count, orders_max_updated)`：positions 按 `(profile, vehicle_id)` 统计 `COUNT(*)` / `MAX(sampled_at)`，orders 仅按 `profile` 统计 `COUNT(*)` / `MAX(updated_at)`（订单表无 vehicle 维度）。若已有标记行且指纹逐字段相同则直接短路返回，**不更新 `checked_at`**。指纹变化时：`positions_count > 0` 则对该作用域执行全量位置同步（不带 `from`）；`orders_count > 0` 则从 `orders` 表读取该 profile 的换电订单同步；随后以 `ON CONFLICT(profile, vehicle_id)` upsert 标记行并写入 `checked_at = Date.now()`。标记仅在一次成功同步后写入；只要有标记写入、位置同步有写入或订单有 upsert，就调用 `recomputeEnergyCosts(scope)`。通过 `withAnalyticsDb` 吞掉异常并 `warnOnce("energy-backfill")`。

## 5. 派生与回填不变量

- `positions` 是车辆日志的原始事实表；`drives`、`vehicle_states`、`software_updates` 都是可由对应 `(profile, vehicle_id)` 的 `positions` 全量重建的派生数据（每次 `recordVehicleLog` 都重建），不是独立事实来源。
- `vehicle_snapshots` 独立于 `positions`，由 `fetch-vehicle.ts` 在采样成功后分别写入；`vehicle_snapshots` 的保留策略不会触碰 `positions`。
- `energy_sessions` / `energy_samples` 由 `positions` 与 `orders` 派生；`energy_backfill_state` 只记录零会话作用域的“上次已扫描”指纹，不替代数据本身。
- 模板 / 测试可依赖的确定性 ID：`drive:${profile}:${vehicleId}:${startAt}`、`state:${profile}:${vehicleId}:${startAt}`、`update:${profile}:${vehicleId}:${version}:${startAt}`、`charge:${profile}:${vehicleId}:${firstAt}`、`swap:${profile}:${vehicleId}:pos:${startAt}`、`swap:${profile}:${vehicleId}:${orderNo}`、`geo-${uuid}`。

## 6. 保留策略

### 6.1 `vehicle_snapshots`（已实现）

`pruneVehicleSnapshots(now = Date.now())` 在 app-server 启动时由 `createAppServices` 调用一次（scripts/app-server.ts）；也可手动调用。常量 `DAY_MS = 24 * 60 * 60 * 1000`，`oldCutoff = now - 90 * DAY_MS`，`recentCutoff = now - 7 * DAY_MS`。整个清理在一个 `BEGIN` / `COMMIT` 事务中执行，异常 `ROLLBACK` 后由 `withDb` 吞掉（`warnOnce("prune-snapshots")`）。

1. **超过 90 天（`sampled_at < oldCutoff`）**：按 `(profile, vehicle_id, localDayKey(sampled_at))` 分组聚合到 `vehicle_daily`（`samples` 为原始行数；`soc_min` / `soc_max` / `soc_avg` 只统计有限 `soc`，无有效值时 NULL，均值分母为有效 `soc` 行数；`range_min` / `range_max` 只统计有限 `range_km`；`mileage_max` 只统计有限 `mileage`），`INSERT OR REPLACE` 写入，然后删除这些原始快照。`aggregatedDays` 为分组数，`removedOldRows` 为删除的原始行数。
2. **7–90 天（`sampled_at >= oldCutoff AND sampled_at < recentCutoff`）**：同一 `(profile, vehicle_id, localDayKey(sampled_at))` 只保留 `sampled_at` 最新的一条，删除更早的行；`dedupedRows` 为删除行数。恰好 90 天前的行归入本档。
3. **最近 7 天（`sampled_at >= recentCutoff`）**：保留全部原始采样。恰好 7 天前的行保留原始数据。

Rust 核心在删除前把第 1、2 档的行原样写进归档（`vehicle_documents` 的 `raw_snapshots/YYYY-MM-DD`，见 [ADR 0031](../adr/0031-keep-raw-snapshots.md)），与删除在同一个事务里；归档失败时整次回滚，不删除任何行。

重复执行幂等：无新的过期行时三项计数均为 0，数据不变。`vehicle_daily.day` 使用 `localDayKey()`（系统本地时区），并非固定 UTC+8；跨时区影子测试需要固定 `TZ`。`vehicle_daily` 仅由本聚合产生；同一自然日再次聚合会覆盖该日聚合行。

### 6.2 `positions`（v1 决策：不自动清理）

**v1 当前行为：`positions` 没有任何自动保留 / 清理策略，全部原始采样长期保留。** 代码中只有 `vehicle_snapshots` 的 `pruneVehicleSnapshots` 会删除数据；`syncEnergyFromPositions` / 补能回填会读取全量或窗口 `positions`，但不会删除它们。任何对 `positions` 的裁剪、降采样或按 7 / 90 天聚合的保留策略都必须在未来 ADR 中裁决，并遵循第 2.3 节版本 / 影子测试更新流程；在那之前不得假设 `positions` 会被自动清理。

## 7. 契约校验与测试

- 专项测试：scripts/sqlite-contract.test.ts（`node --import tsx --test scripts/sqlite-contract.test.ts`），覆盖：
  - 全新库：`user_version = 1`、恰好 18 张业务表与 8 个显式索引、`journal_mode = wal`；
  - 预置含部分旧表与历史行的 v0 库：升级后补齐 15 表、版本 1、行保留；重新打开保持版本 1 且数据不丢；
  - 旧 `nio-dash.db`：复制为 `nio-mate.db`、补表并戳版本 1，旧库文件不被改动；
  - 连接 pragma：`journal_mode` 可观测为 `wal`；另一进程持写锁时本连接写入会等待锁释放（`busy_timeout = 5000`）；
  - 高于 1 的 `user_version` 不被降级；
  - docs/contracts/sqlite.ddl.sql 与 scripts/analytics-store.ts 的 DDL 逐行一致（忽略注释与首尾空白）。
- 关联回归测试：scripts/analytics-store.test.ts、scripts/analytics-retention.test.ts、scripts/vehicle-log.test.ts、scripts/energy-log.test.ts。

## 8. 冻结检查清单

- [x] 连接 pragma：`journal_mode=WAL`、`synchronous=NORMAL`、`foreign_keys=ON`、`busy_timeout=5000`。
- [x] `PRAGMA user_version = 1` 与幂等迁移（空库、v0 `nio-mate.db`、旧 `nio-dash.db` 复制路径）；`> 1` 不降级。
- [x] 15 张表 / 8 个索引完整 DDL，冻结列顺序、类型、NOT NULL、默认值、PK / UNIQUE / 部分唯一索引。
- [x] `drives` 阈值：`MIN_MOVE_METERS = 80`、`0.08` km（源码字面量）、`EDGE_GAP_MS = 2h`；`DEFAULT_USABLE_KWH = 75`。
- [x] `energy_sessions`：`kind` / `source` / `cost_source` / `confidence` / `order_no` / 能量估算 / 分数段常量 / 围栏加性计费与优先级 / 手动覆写保留规则。
- [x] `energy_samples`、`geofences`、`energy_backfill_state`、`orders`、`checkin_records`、`vehicle_snapshots`、`vehicle_daily`、`notifications`、`car_settings`、`global_settings` 语义。
- [x] canonical scope 规则与 `notifications` 全局定位。
- [x] 保留策略：`vehicle_snapshots` 7 / 90 天三档；`positions` v1 不自动清理（需未来 ADR）。
- [x] 版本策略：任何 schema 变更 = ADR + `user_version` 递增 + 影子测试 / 本契约更新。
