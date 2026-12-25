# 影子比对契约（Shadow Compare，D13）

> 状态：Phase 1 影子语料与比对基线（TS oracle 确定性回放 + canonical 快照比较）。
> 权威实现：`scripts/shadow-preload.ts`（确定性覆盖）、`scripts/shadow-run.ts`（manifest 回放与字段投影）、`scripts/shadow-compare.ts`（规范化 / 比较 / 子进程启动 / CLI）、`scripts/shadow-compare.test.ts`（重复性、基线与变异校验）。
> 语料：`fixtures/shadow/scenarios/<id>/manifest.json` + `expected.json`。
> 关联文档：[sqlite.md](sqlite.md)（表结构 / WAL / 回填标记）、[scope.md](scope.md)（profile / vehicleId 作用域）、[files.md](files.md)（数据目录与备份）。
> 基线：`main @ 64537d9` 加 D13 影子工具、语料与文档。

## 1. 定位与边界

影子比对把 **TS 实现作为 oracle**：同一份场景 manifest（固定 TZ、固定 `now`、固定输入）在独立临时数据目录中重放，产出固定字段的 canonical JSON 快照；未来 Rust 实现用同一 manifest 生成同形状快照，再交给 `scripts/shadow-compare.ts` 做规范化比较。

边界：

- 只覆盖 SQLite 派生的车辆日志与补能领域查询（`listDrives`、`listVehicleStates`、`listSoftwareUpdates`、`listEnergySessions`、`getEnergySession`、`summarizeEnergy`、`listGeofences`、`getDriveDetail`），外加一个只读诊断查询 `energyBackfillState` 用于观察 `energy_backfill_state` 回填标记。不覆盖 HTTP 路由、JSON 文件、登录 / 抓取 / 网络与 UI。
- 回放只调用 `scripts/vehicle-log.ts`、`scripts/energy-log.ts`、`scripts/analytics-store.ts` 的导出函数；不修改生产代码，不访问生产数据库。
- 快照只保留第 3 节列出的文档化字段；不把 SQLite 原始行、未声明字段或临时文件路径写入快照。
- `TZ` 目前仅支持 `Asia/Shanghai`（`scripts/shadow-compare.ts` 与 `scripts/shadow-run.ts` 中的 `SUPPORTED_TZ`）；其它时区需要先扩展契约。

## 2. Manifest schema

manifest 为 JSON 对象，位于 `fixtures/shadow/scenarios/<id>/manifest.json`。`scripts/shadow-run.ts#parseManifest` 做严格校验：未知 op / query type、重复查询名、非 `Asia/Shanghai` 时区、非整数 `now`、缺失字段都会直接报错。

| 字段 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `scenario` | string | 是 | 场景 id，必须与目录名一致（测试断言） |
| `tz` | `"Asia/Shanghai"` | 是 | 回放时注入子进程 `TZ` 环境变量 |
| `now` | integer（epoch ms） | 是 | 固定时钟；注入 `NIO_SHADOW_NOW`，并必须满足 `Date.now() === now` |
| `description` | string | 否 | 人读说明，不进入快照 |
| `scope` | `{ profile, vehicleId }` | 是 | 默认作用域；对应 `EnergyScope` |
| `steps` | Step[] | 是 | 按数组顺序执行写路径 |
| `queries` | Query[] | 是 | 回放结束后执行；每个查询产出 `outputs[name]` |

`profile` / `vehicleId` 均为非空字符串，含义与 `docs/contracts/scope.md` 一致；影子场景使用 `shadow-*` 合成 profile，不复用真实账号 profile。

### 2.1 Step

所有 Step 可带可选 `scope`（完整 `{ profile, vehicleId }`），缺省用 manifest 的 `scope`。Step 按顺序执行，`scope` 传给对应领域函数：

| `op` | 额外字段 | 调用的领域函数 | 说明 |
|---|---|---|---|
| `recordVehicleLog` | `positions: VehicleLogPosition[]` | 逐条 `recordVehicleLog(pos)` | 每个元素必须包含 `VehicleLogPosition` 全部字段（可空字段写 `null`）；`profile` 可省略，缺省走领域函数默认 `local`。同一 `(profile, vehicle_id, sampled_at)` 重复记录时由 `INSERT OR REPLACE` 覆盖（后写生效） |
| `recordOrdersToDb` | `orders: ServiceOrder[]` | `recordOrdersToDb(orders, scope.profile)` | 订单按 `src/lib/change.ts#ServiceOrder` 原样存储到 `orders` 表；`orders` 表只按 `profile` 归属 |
| `createGeofence` | `input: GeofenceInput` | `createGeofence(scope, input)` | 参数校验与归一化由领域函数负责（无效参数抛错） |
| `syncEnergyFromPositions` | 可选 `from?: number` | `syncEnergyFromPositions(scope, from === undefined ? undefined : { from })` | 不传 `from` 时全量扫描；传 `from` 时带前驱回溯（`loadPositionsFrom`） |
| `syncSwapOrdersFromDb` | — | `syncSwapOrdersFromDb(scope)` | 从 `orders` 表读取 `scope.profile` 的 `pe_shaman_change` 订单；仅已完成 / 已支付且未取消的订单入账；同一批订单必须存在于 `orders` 表 |
| `ensureEnergyBackfilled` | — | `ensureEnergyBackfilled(scope)` | 仅在会话数为 0 时扫描并写 `energy_backfill_state` 指纹标记 |
| `overrideEnergyCost` | `id: string`，`cost: number \| null`，可选 `notes?: string \| null` | `overrideEnergyCost(scope, id, { cost, notes? })` | `cost` 必须显式给出（可为 `null` 清除手动费用）；`notes` 字段**存在**时原样传入（`null` 清除、字符串由领域函数 trim 且空串转 `null`），**省略**时保留既有备注 |

注意：

- 回放不提供 `saveCarSettings` op，charging / swap 的 SOC 增量能量使用 `scripts/vehicle-log.ts#DEFAULT_USABLE_KWH`（当前为 `75`）。场景中未设置车辆可用电量，因此 `energyKwh = round2((endSoc - startSoc) / 100 * 75)`。
- 所有写路径内部的 `Date.now()`（`recordOrdersToDb` 的 `updated_at`、`createGeofence` 的 `createdAt`/`updatedAt`、`syncEnergyFromPositions` / `syncSwapOrdersFromDb` / `ensureEnergyBackfilled` / `overrideEnergyCost` 的 `created_at`/`updated_at`/`checked_at`）都被固定为 `manifest.now`。
- Swap 相关窗口沿用生产常量（`scripts/energy-log.ts`）：`SWAP_SOC_BRACKET_MS = 60 min`、`SWAP_MATCH_GAP_MS = 10 min`、`SWAP_DEFAULT_WINDOW_MS = 10 min`、`CHARGE_MAX_GAP_MS = 2 h`、`SWAP_MAX_GAP_MS = 30 min`。

### 2.2 Query

每个 Query 必须有唯一 `name`（非空字符串）和受支持的 `type`；可选 `scope` 覆盖默认作用域。查询在全部 step 之后执行，执行顺序不影响结果；`outputs` 的键按 `name` 字典序输出。

| `type` | 额外字段 | 领域函数与输出 |
|---|---|---|
| `listDrives` | 可选 `limit` | `listDrives(scope.profile, scope.vehicleId[, limit])` → `DriveRecord[]` |
| `listVehicleStates` | 可选 `limit` | `listVehicleStates(scope.profile, scope.vehicleId[, limit])` → `VehicleStateRecord[]` |
| `listSoftwareUpdates` | 可选 `limit` | `listSoftwareUpdates(scope.profile, scope.vehicleId[, limit])` → `SoftwareUpdateRecord[]` |
| `listEnergySessions` | 可选 `query: { kind?, from?, to?, limit?, offset? }` | `listEnergySessions(scope, query)` → `{ sessions: EnergySessionRecord[], total: number }` |
| `getEnergySession` | `id: string` | `getEnergySession(scope, id)` → `{ session, samples } \| null` |
| `summarizeEnergy` | 可选 `query: { kind?, from?, to? }` | `summarizeEnergy(scope, query)` → `EnergySummary`（含 `monthly`） |
| `listGeofences` | — | `listGeofences(scope)` → `GeofenceRecord[]` |
| `getDriveDetail` | `id: string` | `getDriveDetail(scope, id)` → `{ drive, positions } \| null` |
| `energyBackfillState` | — | 影子诊断：通过 `queryAnalyticsDb` 读取 `energy_backfill_state`（见 §3.2） |

`id` 由 manifest 显式给出（例如 `charge:<profile>:<vehicleId>:<startAt>`、`swap:<profile>:<vehicleId>:<orderNo>`、`drive:<profile>:<vehicleId>:<startAt>`），用于验证确定性 id 生成与查询语义；生产代码中这些 id 由 `scripts/vehicle-log.ts` / `scripts/energy-log.ts` 生成，不属于 manifest 可自定义字段。

## 3. Canonical JSON 快照

`scripts/shadow-run.ts` 输出到 `--out` 路径的顶层形状固定为四个键：

```json
{
  "scenario": "<manifest.scenario>",
  "tz": "Asia/Shanghai",
  "now": 1780372800000,
  "outputs": { "<query name>": "<query result>" }
}
```

`outputs` 的键按查询 `name` 字典序；每个对象内字段顺序由固定投影函数决定，重复运行逐字节一致（见 §5）。

### 3.1 字段投影（只保留文档化字段）

`scripts/shadow-run.ts` 按源接口逐字段构造输出，不直接展开 SQLite 行或未来新增字段：

| 输出 | 字段来源（全部字段逐项投影） |
|---|---|
| `DriveRecord` | `scripts/vehicle-log.ts#DriveRecord`：`id, profile, vehicleId, startAt, endAt, startLat, startLng, endLat, endLng, distanceKm, durationMin, startSoc, endSoc, startRangeKm, endRangeKm, startMileage, endMileage, avgSpeedKmh, maxSpeedKmh, energyKwh, outsideTempAvg, insideTempAvg` |
| `VehicleStateRecord` | `scripts/vehicle-log.ts#VehicleStateRecord`：`id, profile, vehicleId, state, startAt, endAt` |
| `SoftwareUpdateRecord` | `scripts/vehicle-log.ts#SoftwareUpdateRecord`：`id, profile, vehicleId, version, startAt, endAt` |
| `EnergySessionRecord` | `scripts/energy-log.ts#EnergySessionRecord`：`id, profile, vehicleId, kind, source, startAt, endAt, durationMin, startSoc, endSoc, startRangeKm, endRangeKm, startMileage, endMileage, energyKwh, energySource, maxPowerW, stationName, address, lat, lng, geofenceId, geofenceName, orderNo, orderCost, geofenceCost, manualCost, cost, costSource, currency, notes, confidence, createdAt, updatedAt` |
| `EnergySampleRecord` | `scripts/energy-log.ts#EnergySampleRecord`：`sampledAt, powerW, soc, rangeKm, insideTemp, outsideTemp` |
| `GeofenceRecord` | `scripts/energy-log.ts#GeofenceRecord`：`id, profile, vehicleId, name, lat, lng, radiusM, costPerKwh, costPerMinute, sessionFee, notes, createdAt, updatedAt` |
| `DrivePositionSample` | `scripts/energy-log.ts#DrivePositionSample`：`sampledAt, lat, lng, soc, rangeKm, mileage, vehicleState, chargeState` |
| `EnergySummary` | `scripts/energy-log.ts#EnergySummary` + `EnergySummaryBucket`：`sessionCount, chargeCount, swapCount, energyKwh, chargeEnergyKwh, swapEnergyKwh, cost, chargeCost, swapCost, durationMin, chargeDurationMin, swapDurationMin, from, to, currency, avgCostPerKwh, monthly[{ month, ...bucket }]` |

`null` 原样保留（表示领域层无值），不会转成 `0`、空字符串或省略字段。

### 3.2 诊断查询 `energyBackfillState`

`energyBackfillState` 是影子工具专用只读查询（不对应生产 API），字段固定为：

```json
{
  "profile": "shadow-edge-zero",
  "vehicleId": "v1",
  "positionsCount": 2,
  "positionsMaxAt": 1782842700000,
  "ordersCount": 0,
  "ordersMaxUpdated": null,
  "checkedAt": 1782950400000
}
```

未写入标记时返回 `null`。字段来自 `energy_backfill_state` 的 `positions_count, positions_max_at, orders_count, orders_max_updated, checked_at`（见 `docs/contracts/sqlite.md`），并改名为 camelCase。`checkedAt` 属于 volatile 字段，比较前会被剥离；其余指纹字段参与比对。

### 3.3 id 确定性

- 领域 id（`drive:` / `state:` / `update:` / `charge:` / `swap:` / `swap:...:pos:`）由 `profile`、`vehicleId`、时间戳、版本号或 `orderNo` 拼接，天然确定，**比较时不做 id 规范化**；id 不一致就是差异。
- 唯一随机来源是 `scripts/energy-log.ts#createGeofence` 的 `geo-${randomUUID()}`；预加载把它替换为单调计数器 UUID（见 §4.2），因此同一 manifest 中围栏 id 固定为 `geo-00000000-0000-4000-8000-000000000001`、`...0002`…（按 `createGeofence` step 顺序递增，每个子进程从 1 开始）。

## 4. 确定性机制

### 4.1 进程与数据目录

`scripts/shadow-compare.ts#runTsScenario(manifestPath)`：

1. 读取 manifest，校验 `now`（正整数安全整数）与 `tz === "Asia/Shanghai"`；
2. 每个场景每次运行创建独立临时目录 `nio-shadow-XXXXXX`，其中 `data/` 作为 `NIO_DATA_DIR`，`snapshot.json` 为输出文件；运行结束（无论成功失败）删除该临时目录；
3. 以 `child_process.spawn(process.execPath, args, { cwd: <repo root>, env })` 启动子进程：
   - `args = ["--import", "tsx", "--import", "<repo>/scripts/shadow-preload.ts", "<repo>/scripts/shadow-run.ts", <manifest 绝对路径>, <snapshot 绝对路径>]`
   - 环境变量：`TZ=<manifest.tz>`、`NIO_SHADOW_NOW=<manifest.now>`、`NIO_DATA_DIR=<临时 data/>`、`NIO_PROJECT_ROOT=<repo root>`；并显式删除继承的 `NIO_SHADOW_PRELOAD`，确保由预加载自身设置；
4. 子进程退出码非 0 时抛出包含 stderr / stdout 的错误；成功则读取 `snapshot.json` 并返回解析后的对象（原始快照，未做 volatile 剥离 / 排序）。

直接运行 `scripts/shadow-run.ts` 时若未设置 `NIO_DATA_DIR`，runner 会自行创建临时目录并在结束时清理；若已设置（例如由 `runTsScenario` 传入），runner 只写不删，由调用方清理。

### 4.2 预加载覆盖（`scripts/shadow-preload.ts`）

预加载在任何领域模块导入前执行，**只覆盖以下两处**：

1. **固定时钟**：读取 `NIO_SHADOW_NOW`（必须是正整数字符串），校验为安全正整数后执行 `Date.now = () => fixedNow`。`NIO_SHADOW_NOW` 缺失或非法时预加载直接抛错。
   - `new Date(ts)` / `new Date(y, m, ...)` 带参构造保持原样；**无参 `new Date()` 不被覆盖**。回放调用链（`scripts/vehicle-log.ts`、`scripts/energy-log.ts`、`scripts/analytics-store.ts`）不调用无参 `new Date()`；`summarizeEnergy` 的月度分桶使用显式 `new Date(session.startAt + SHANGHAI_OFFSET_MS)`（`SHANGHAI_OFFSET_MS = 8 * 3600 * 1000`），另有本地日期函数（如 `src/lib/date-utils.ts#localDayKey`）在回放查询中不被调用。
   - 回放路径中的 `Date.now()` 调用点：`scripts/analytics-store.ts#recordOrdersToDb`，以及 `scripts/energy-log.ts` 的 `recomputeEnergyCosts`、`syncEnergyFromPositionsTx`、`syncSwapOrdersTx`、`ensureEnergyBackfilled`、`overrideEnergyCost`、`createGeofence`、`updateGeofence`。
2. **确定性 UUID**：把 `node:crypto` 的 `randomUUID` 替换为单调计数器：
   `00000000-0000-4000-8000-${String(++counter).padStart(12, "0")}`（RFC 4122 形状，第三段版本位 `4`、第四段变体位 `8`，计数器从 `1` 开始，每个子进程重置）。
   - 因为 `scripts/energy-log.ts` 使用命名导入 `import { randomUUID } from "node:crypto"`，预加载在打补丁后调用 `module.syncBuiltinESMExports()`，把 CJS 导出变更同步到内置模块的 ESM 命名导出，确保 `createGeofence` 拿到确定性实现。
   - 当前领域模块中唯一使用随机 id 的位置是 `scripts/energy-log.ts#createGeofence`（`id: \`geo-${randomUUID()}\``）；没有其他 `randomUUID` / `randomBytes` / `Math.random` 调用点进入回放。

预加载最后设置 `NIO_SHADOW_PRELOAD=1`。`scripts/shadow-run.ts#assertShadowClock` 在上报前校验：`NIO_SHADOW_PRELOAD === "1"`、`NIO_SHADOW_NOW` 与 `manifest.now` 一致、`Date.now() === manifest.now`；任一不满足即失败，防止“忘了预加载却生成看似正常的快照”。

### 4.3 重复性证明

`scripts/shadow-compare.test.ts` 对 `fixtures/shadow/scenarios` 下每个场景：

1. 连续两次调用 `runTsScenario(manifestPath)`（两个独立子进程、两个独立临时目录），断言两次解析结果 `deepEqual`；
2. 断言顶层键恰为 `["scenario", "tz", "now", "outputs"]`，`scenario` / `tz` / `now` 与 manifest 一致；
3. 断言 `compareSnapshots(expected, actual).equal === true`；
4. 断言 `actual` 与 `expected.json` 原始对象 `deepEqual`（基线过期时必须用 `--update` 重新生成）。

## 5. 规范化与比较规则（`scripts/shadow-compare.ts`）

### 5.1 `canonicalize` / `normalize`

- 不修改入参，深拷贝后返回规范化结果；`normalize` 是 `canonicalize` 的别名。
- **Volatile 字段剥离**：任意对象层级删除以下键（`VOLATILE_FIELDS`）：
  `createdAt`、`updatedAt`、`checkedAt`、`created_at`、`updated_at`、`checked_at`、`exportedAt`、`exported_at`。
  TS 领域记录使用 camelCase（`createdAt` / `updatedAt`）；snake_case 与 `exportedAt` 为 SQLite 列名或未来 Rust / 导出快照预留。除此之外的所有字段（包括 `now`、`startAt`、`endAt`、`sampledAt`、`positionsMaxAt`、`ordersMaxUpdated` 等）都参与比较。
- **对象键排序**：所有对象键按 UTF-16 码元字典序（`<` / `>`，非 `localeCompare`）重排；值为 `undefined` 的键按 JSON 语义省略。
- **数组排序（稳定键）**：先递归规范化元素，再按下列规则排序；排序后比较的是语义集合，**不比较查询返回顺序**（例如 `listDrives` 的 `startAt DESC`）：

  | 优先级 | 条件（全部元素满足） | 排序键 |
  |---|---|---|
  | 1 | 全是 number | 数值升序 |
  | 2 | 全是 string | 码元字典序 |
  | 3 | 全是对象且都有 number `sampledAt` | `sampledAt`，再按 canonical JSON |
  | 4 | 全是对象且都有 string `month` | `month`，再按 canonical JSON |
  | 5 | 全是对象且都有 number `startAt` | `startAt`，再 `id`（字符串；非字符串按空串），再 canonical JSON（覆盖 `drives` / `vehicle_states` / `software_updates` / `energy_sessions.sessions`） |
  | 6 | 全是对象且都有 string `name` 与 number `radiusM` | `name`，再 `id`，再 canonical JSON（覆盖 `geofences`） |
  | 7 | 全是对象且都有 string `day` | `day`，再 canonical JSON |
  | 8 | 其它 | 元素 canonical JSON 的码元字典序 |

  空数组和单元素数组保持原样。若未来输出新增数组形状，需要在 `canonicalArraySort` 补充显式稳定键，并在本文档登记。

- 未做 id 变换（见 §3.3）；也不做单位换算、取整或字符串 trim。

### 5.2 `compareSnapshots(expected, actual, options?)`

返回 `{ equal: boolean, diffs: DiffEntry[] }`；`equal === true` 当且仅当 `diffs` 为空。两边先各自 `canonicalize`，再递归比较。

**数值规则**（`DEFAULT_FLOAT_TOLERANCE = 0.01`，`options.floatTolerance` 可覆盖，必须是非负有限数）：

- 两个有限数且**都是整数**（`Number.isInteger`）：精确相等（时间戳、计数、整数时长等）。
- 至少一边不是整数（浮点字段：kWh、km、费用、速度、温度、SOC、经纬度、半径等）：`Math.abs(expected - actual) <= floatTolerance` 视为相等；默认 `0.01`。若一侧恰为整数、另一侧为小数（例如 REAL 字段取整后得到 `10`），按小数容差比较。
- 非有限数（`NaN` / `Infinity`）：按 `Object.is` 精确比较。
- 字符串、布尔、`null`：精确相等。
- 类型不同（例如 number vs string、object vs array、null vs object）：`type-mismatch`。

**差异条目** `{ path, expected, actual, reason }`：

| `reason` | 触发条件 | `path` / 取值 |
|---|---|---|
| `missing-key` | expected 有、actual 无该对象键 | 键路径；`expected` 为期望值，缺失侧 `actual` 为 `null` |
| `extra-key` | actual 多出对象键 | 键路径；`expected` 为 `null`，`actual` 为实际值 |
| `array-length` | 两边都是数组但长度不同；继续比较公共前缀 | `<数组路径>.length`；`expected` / `actual` 为长度数字 |
| `type-mismatch` | 一方为对象 / 数组而另一方不是，或标量类型不同 | 当前路径 |
| `number-mismatch` | 数字精确比较或容差比较失败 | 当前路径 |
| `value-mismatch` | 同类型字符串 / 布尔 / `null` 不相等 | 当前路径 |

路径格式：根为 `$`，标识符键用 `.key`（`/^[A-Za-z_$][A-Za-z0-9_$]*$/`），其它键用 `["<JSON 字符串>"]`，数组下标用 `[i]`。示例：`$.outputs.drives[0].distanceKm`、`$.outputs.geofences.length`、`$.outputs.charge1Detail.session.costSource`。

注意：缺失侧的 `expected` / `actual` 输出 `null`（JSON 无法表达 `undefined`），以 `reason` 区分“字段缺失”与“字段值就是 null”。

## 6. 场景语料（`fixtures/shadow/scenarios`）

至少 3 个合成场景，全部使用独立 `shadow-*` profile、虚构 VIN `TESTVIN0000000001` 与显式 epoch 毫秒；不包含真实账号 / 车辆 / 订单数据。`expected.json` 由 `tsx scripts/shadow-compare.ts --scenario <id> --update` 生成并纳入版本管理。

| 场景 | 默认 scope | 覆盖点 |
|---|---|---|
| `charge-drive-charge` | `shadow-charge / v1` | 家充（`家充` 围栏：15 kWh、20 min、10 元）→ 跨 Asia/Shanghai 午夜行程（23:30–00:10 CST，SOC 80→70，7.5 kWh）→ 00:30 软件版本 `2.1.0`→`2.2.0` → 目的地充电（`公司充电` 围栏：15 kWh、40 min、24 元）；月度分桶 `2026-05` / `2026-06`、2026-06-01 本地日范围查询、`drives` / `getDriveDetail` / `states` / `updates` / `energySessions` / `summarizeEnergy` / `geofences` / 两个 `getEnergySession` |
| `swap-order-enrichment` | `shadow-swap / v1` | 3 笔已完成 `pe_shaman_change` 订单 + 邻近位置 + `虹桥换电站围栏`；SOC 括号能量、采样窗口（含 `end+5min` 边界与窗口外采样排除）、地址 / 站点名解析、取消订单与非换电订单被忽略；费用优先级：`SW-ENRICH-1` 订单价 30 胜过围栏价 37.5；`SW-ENRICH-2` 无订单价回落围栏价 32（手动 99 后清除手动，备注保留）；`SW-ENRICH-3` 手动 20.5 胜过订单价 28.8 与围栏价 31.5 |
| `edge-cases` | `shadow-edge / v1`；零会话 scope `shadow-edge-zero / v1` | 无效 GPS（`0,0` 与 `null`）在行程距离与 `getDriveDetail` 中被过滤；单样本充电（`confidence: low`、`energyKwh: null`、`durationMin: null`）；同一时间戳重复采样去重为 1 条；00:02 CST 跨零点软件版本变化；零会话 scope 两次 `ensureEnergyBackfilled` 写入并短路 `energy_backfill_state` 标记（`positionsCount: 2`、`ordersCount: 0`），`energyBackfillState` 输出标记指纹 |

场景查询里使用的 `id` 为确定性 id（如 `charge:shadow-charge:v1:1780238400000`、`swap:shadow-swap:v1:SW-ENRICH-1`、`drive:shadow-edge:v1:1782834720000`），在 `manifest.json` 中显式给出。

## 7. Rust 侧如何比对

未来 Rust 实现需对同一 `manifest.json`：

1. 在隔离临时数据目录中按 §2 的步骤顺序重放（同样的固定 UTC 毫秒、`Asia/Shanghai` 时区、默认 `DEFAULT_USABLE_KWH = 75`、相同窗口常量与费用优先级）；
2. 用与 §3 相同的字段名（camelCase）和顶层四键形状输出一个 JSON 快照文件；`createdAt` / `updatedAt` / `checkedAt` / `exportedAt`（或 snake_case 变体）可输出也可省略，比较时会被剥离；
3. 运行：

```bash
tsx scripts/shadow-compare.ts --scenario <id|dir> --actual <rust-snapshot.json>
```

- 默认从 `fixtures/shadow/scenarios/<id>/expected.json` 读取 TS 基线，与 `--actual` 指定的 Rust 快照做规范化比较。
- 一致：stdout 输出 `shadow compare OK: <id>`，退出码 `0`。
- 不一致：stdout 输出 `JSON.stringify(diffs, null, 2)`（`DiffEntry[]`），退出码 `1`；arg / IO / 解析错误输出到 stderr，退出码 `2`。
- `--actual` 不能与 `--update` 同时使用。
- `--only-outputs <name,...>`：只比较列出的 `outputs` 键（其余键在 expected 与 actual 两侧同时忽略），用于 Rust 增量实现逐项对齐。请求的键必须存在于 `expected.json`；不能与 `--update` 同时使用；actual 缺少请求键时仍报告 `missing-key` 差异。
- Rust 侧当前实现：`crates/nio-shadow`（调用 `nio-core` / `nio-store`），已输出 `listDrives` / `listVehicleStates` / `listSoftwareUpdates` / `getDriveDetail` 以及能量域 `listEnergySessions` / `getEnergySession` / `summarizeEnergy` / `listGeofences` 对应查询；可重放 `recordVehicleLog` / `recordOrdersToDb` / `createGeofence` / `syncEnergyFromPositions` / `syncSwapOrdersFromDb` / `overrideEnergyCost`（`geo-` UUID 计数按每进程从 1 递增）。查询作用域内存在尚未支持的写步骤（当前仅 `ensureEnergyBackfilled`）时，该作用域的能量查询输出会省略；`energyBackfillState` 与其余未实现查询类型在所有场景中省略，需配合 `--only-outputs` 比对。

`--update` 仅用于更新 TS 基线（`expected.json`），会覆盖该场景的 `expected.json` 为当前 TS runner 的原始快照；更新后必须重新跑 `scripts/shadow-compare.test.ts`，并在评审中说明变更来源。不要用 `--update` 去“修掉” Rust 与 TS 的真实差异。

## 8. 变异校验（Mutation Proof）

仅“TS 对 TS 自检”不能证明比较器能发现偏差；`scripts/shadow-compare.test.ts` 额外注入已知差异并断言必须失败：

| 变异 | 期望 |
|---|---|
| 把 `$.outputs.drives[0].distanceKm` 加 `0.5`（超过容差） | `equal=false`；diff `reason: number-mismatch`，路径精确匹配，`expected/actual` 为原值 / 变异值 |
| 把 `distanceKm` 加 `0.004`（容差内） | `equal=true` |
| 把整数 `durationMin` 加 `1` | `equal=false`；整数仍精确比较 |
| 改写字符串 `$.outputs.charge1Detail.session.costSource` | `equal=false`；`reason: value-mismatch`，路径命中 |
| 删除数组元素（`geofences.pop()`） | `equal=false`；`$.outputs.geofences.length` 的 `array-length` diff |
| 替换数组元素（`drives[0] = { ...drives[0], id: "drive:mutated" }`） | `equal=false`；`$.outputs.drives[0].id` 的 `value-mismatch` |
| 新增对象键 `$.outputs.drives[0].unexpectedField` | `equal=false`；`reason: extra-key`，`expected: null` |
| 删除对象键 `durationMin` | `equal=false`；`reason: missing-key`，`actual: null` |
| 修改 / 新增 volatile 字段（`createdAt`、`updatedAt`、`created_at`、`checked_at`、`exportedAt` 等） | `equal=true`（按设计忽略） |
| 反转数组顺序（`geofences` / `states` / `drives`） | `equal=true`（按稳定键重排） |

另外测试会验证 `compareSnapshots` 不修改入参、对象键排序与 `normalize` 别名行为。

## 9. 如何运行

```bash
# 聚焦测试（含 3 个场景的重复性 / 基线 / 变异校验）
node --import tsx --test scripts/shadow-compare.test.ts

# 类型检查
npm run typecheck

# 用 TS oracle 重新比对某个场景（不带 --actual 时现场运行 runner）
tsx scripts/shadow-compare.ts --scenario charge-drive-charge

# 比较外部（例如 Rust）快照
tsx scripts/shadow-compare.ts --scenario charge-drive-charge --actual /tmp/rust-snapshot.json

# 生成 Rust 快照并只比较已实现的 outputs（charge-drive-charge 当前全部输出）
cargo run -q -p nio-shadow -- fixtures/shadow/scenarios/charge-drive-charge/manifest.json /tmp/rust-snapshot.json
tsx scripts/shadow-compare.ts --scenario charge-drive-charge \
  --only-outputs drives,driveDetail,states,updates,energySessions,energySessionsJune1,energySummary,energySummaryJune1,geofences,charge1Detail,charge2Detail \
  --actual /tmp/rust-snapshot.json

# 运行最新 TS runner 并更新基线
tsx scripts/shadow-compare.ts --scenario edge-cases --update

# 直接运行 runner（调试用，需自行提供固定环境与预加载）
TZ=Asia/Shanghai NIO_SHADOW_NOW=1780372800000 NIO_DATA_DIR=/tmp/nio-shadow-data \
  node --import tsx --import ./scripts/shadow-preload.ts scripts/shadow-run.ts \
  fixtures/shadow/scenarios/charge-drive-charge/manifest.json /tmp/snapshot.json
```

`--scenario` 接受场景 id（解析为 `fixtures/shadow/scenarios/<id>`）、包含 `manifest.json` 的目录路径，或 manifest 文件路径。当前未在 `package.json` 添加 npm script；上述命令直接从仓库根目录运行。

## 10. 数据隔离与生产快照指引

- **影子回放**始终使用每次运行新建的临时 `NIO_DATA_DIR`（`runTsScenario` 的 `nio-shadow-XXXXXX/data`），不读取、不写入生产 `data/` 或用户数据目录；runner 通过 `NIO_DATA_DIR` 与 `NIO_PROJECT_ROOT` 控制路径，场景 profile 全部为 `shadow-*` 合成值。临时目录在运行结束删除。
- 需要把真实数据纳入影子语料时：先在**隔离副本**上生成快照（例如 SQLite online backup API、`VACUUM INTO`，或停止所有写入者后连同 `-wal` / `-shm` 一起复制），再脱敏并固化为 `manifest.json` / `expected.json`。影子运行本身始终只写临时目录。
- **不要复制运行中的 live WAL 文件**（`nio-mate.db` + 正在写入的 `-wal` / `-shm`）作为快照：WAL 未 checkpoint 时单独拷贝可能得到不一致或损坏的数据库；`docs/contracts/sqlite.md` 记录当前连接使用 `journal_mode = WAL`、`synchronous = NORMAL`，运行时 `-wal` 可能保留未合并内容。生产快照只能使用 SQLite online backup、`VACUUM INTO`，或在停写者后连同侧车文件一致复制。
- 若同时导出 JSON 文件（非本工具范围）与 SQLite，应在同一个静默窗口内复制，保证“同点”一致；本工具的 manifest 回放不依赖运行中的生产进程。
- `fixtures/shadow/` 只提交合成 / 脱敏数据与本契约产物，不提交真实 token、账号、手机号、VIN、精确家庭地址或数据库文件。
