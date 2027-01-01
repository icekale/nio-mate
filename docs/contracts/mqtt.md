# MQTT 发布与 Home Assistant Discovery 契约（新设计，无 TS oracle）

> 状态：**已实现**（`crates/nio-mated/src/mqtt.rs`，2026-12-27）。与最初冻结内容不同的地方见 [ADR 0017](../adr/0017-mqtt-publisher.md)、[ADR 0022](../adr/0022-mqtt-coverage.md) 和 [ADR 0058](../adr/0058-home-assistant.md)，本文已按实现更新。Home Assistant 直接读取时拿到的是同一份 `state`。
> 基线：main @ 64537d9
> 决策：D8（docs/rust-tauri-migration-plan.md §13）——Postgres / Grafana / Mosquitto 继续**可选、默认关闭**，外部 broker 优先；Phase 0 **不新增 MQTT TS 发布器**，MQTT 按“**新设计契约（无 TS oracle）**”冻结，并附完整 payload / HA discovery fixtures（见 §13、§4.7）。
> 本文件是唯一设计来源，`fixtures/mqtt/state-example.json` 与 `fixtures/mqtt/discovery-example.json` 是规范样例；**任何未来实现（TS 或 Rust）必须逐字段匹配本契约与 fixtures**。
> 变更策略：本契约按 docs/rust-tauri-migration-plan.md §4.8 冻结；任何变更必须带 ADR、版本号策略说明与 fixtures / 比对更新（见 §7）。

相关依据（现有数据模型，仅用于字段派生，不是 MQTT 实现）：
- `apps/session/account.ts#vehicleKey`（第 96-98 行）、`scripts/nio-session.ts#NioSession.connect`（profile 计算）；
- `src/lib/vehicle.ts`（`VehicleResponse`、`VehicleSnapshot`、`snapshotFromResponse`、`coerceVehicleStatus`）、`scripts/fetch-vehicle.ts#persistVehicle`；
- `scripts/vehicle-log.ts`（`VehicleLogPosition`、`DriveRecord`、`SoftwareUpdateRecord`、`stateOfPosition`、`buildDrives`、`buildSoftwareUpdates`、`DEFAULT_USABLE_KWH`、`MIN_MOVE_METERS`、`EDGE_GAP_MS`）；
- `scripts/energy-log.ts`（`EnergySessionRecord`、`GeofenceRecord`、`matchGeofence`、id 生成规则）；
- `scripts/tray-panel.ts#buildTrayDashboard`、`scripts/fetch-vehicle.ts`、`scripts/vehicle-alerts.ts`。

---

## 1. 标识、坐标与隐私规则

### 1.1 car_id：稳定的车辆作用域键

主题中的 `<car_id>` 必须使用与 `apps/session/account.ts#vehicleKey` 完全一致的规则（24 位小写十六进制）：

```ts
// profile（scripts/nio-session.ts#connect）
const profile = sha256(userId).slice(0, 24);
// vehicleKey（apps/session/account.ts#vehicleKey）
const car_id = sha256(profile + ":" + rawVehicleId).slice(0, 24);
```

其中 `userId` 为登录账号标识，`rawVehicleId` 为蔚来车辆原始 id；两者只用于本地计算，**不得出现在主题或 payload 中**。

无账号 / 未选车 / 手工配置回退（与现有持久化作用域一致，见 `scripts/fetch-vehicle.ts#persistVehicle`）：

```ts
const profile = login?.profile ?? "local";
const vehicleId = login?.vehicleId ?? "default";
const car_id = sha256(profile + ":" + vehicleId).slice(0, 24);
```

有账号但尚未选择车辆（`login.vehicleId === null`）时，`profile` 仍为 `login.profile`，`vehicleId` 回退 `"default"`；无账号时 `profile` 为 `"local"`。该派生与 docs/contracts/session-format.md 中 `vehicleKey` 的固定向量采用同一实现。

固定示例（供实现自检，可用 `node:crypto` 复算）：
- 合成账号 fixture：`profile = e30fe869c1fb3f838da34042`（`sha256("demo-user-10001")[:24]`），`rawVehicleId = "demo-vehicle-0001"`，`car_id = 1d04e9d8e8538f999b4f3f68`；
- 本地回退：`car_id = d660d1027dd71f38ad1524be`（`sha256("local:default")[:24]`）。

规则：
- 同一账号 + 同一车辆跨重启、跨进程稳定；不同账号 / 车辆不会冲突；不随车辆显示名或排序变化。
- 登录后发布账号里的**每辆车**，与选中哪辆无关。车辆离开账号、退出登录或关闭 MQTT 时，它的 availability 置 `offline`（retained）并清除 discovery。
- 发现配置的 `device.identifiers` 与 `unique_id` 均基于 `car_id`，不暴露原始车辆 id。

### 1.2 不透明引用（事件 id）

现有内部记录 id 含有 `profile` 与原始 `vehicleId`，**禁止直接发布**：
- 能量会话：`charge:${profile}:${vehicleId}:${firstAt}`、`swap:${profile}:${vehicleId}:...`（scripts/energy-log.ts）；
- 行程：`drive:${profile}:${vehicleId}:${startAt}`（scripts/vehicle-log.ts#buildDrives）；
- 软件更新：`update:${profile}:${vehicleId}:${version}:${ts}`（scripts/vehicle-log.ts#buildSoftwareUpdates）。

事件使用 24 位小写十六进制的不透明引用：

```ts
ref(internalId) = sha256(car_id + ":" + internalId).slice(0, 24)
```

- 能量会话事件：`session_ref = ref(record.id)`；
- 行程事件：`drive_ref = ref(record.id)`；
- 软件更新事件：`update_ref = ref(record.id)`；
- 地理围栏 id 为 `geo-${randomUUID()}`（随机 UUID，不含账号/车辆信息），可直接作为 `geofence.id` 发布。

### 1.3 坐标与时间

- 时间一律为 **epoch 毫秒（ms）**，字段以 `_at` 结尾（如 `sampled_at`、`start_at`、`end_at`、`published_at`、`updated_at`），与现有 JSON / SQLite 一致。
- 坐标一律为 **WGS-84**，与 `VehicleSnapshot.lat/lng`（`snapshotFromResponse` 已通过 `mapCoordsFromGcj02` 从 GCJ-02 转换）、`positions` 表与 `geofences` 表一致；**不得发布原始 GCJ-02 坐标**（apps/web/modules/modules.js 明确标注地理围栏坐标为 WGS-84）。
- 经度 `longitude`、纬度 `latitude` 分字段，顺序与 `GeofenceRecord` 相同。

### 1.4 隐私与安全边界

任何主题与 payload 中不得出现：
- 原始 Vehicle ID、`profile`、`userId`、手机号、token、cookie、密码、登录设备指纹；
- 原始内部记录 id（含 profile/vehicleId，见 §1.2）；
- 会话文件名 / 本地路径。

可按契约发布：车辆显示名 / 车型（设备元数据）、车况、位置（WGS-84）、围栏名称与坐标、补能站名称 / 地址、费用、订单号（`order_no`，可空）。MQTT 是用户自建集成通道，broker 必须由用户控制访问权限；建议启用 TLS 与鉴权（§2）。

---

## 2. Broker 策略与环境变量

### 2.1 D8 决策与连接策略

- **默认关闭**：`NIO_MQTT_ENABLED=0`（默认）时，不连接 broker、不发布任何主题、不发送 discovery、不注册 LWT；对主应用与拉取流程零影响。
- **外部 broker 优先**：不内置、不强制启动 Mosquitto；Postgres / Grafana / Mosquitto 均为可选、默认关闭。若未来随项目提供可选 Compose profile，必须默认不启用、不硬编码账号密码。
- **连接失败不阻塞主流程**：启用后连接失败 / 鉴权失败 / 断开只记录日志并按退避重连；不得阻塞采集、HTTP API 或 UI。配置错误时按“失败关闭”（保持禁用）处理。
- **TLS 与鉴权**：支持 `mqtt://` 与 `mqtts://`；`mqtts://` 必须校验证书，**不提供**跳过证书校验的环境变量。用户名 / 密码可为空（匿名 broker）或由 broker 要求；密码不得写入日志或 payload。
- **Client ID**：由实现生成稳定且不暴露隐私的客户端标识（例如基于数据目录的随机/哈希后缀，避免多实例互踢）；不得使用原始车辆 id / userId 作为 client id。LWT 在 CONNECT 时注册：

| LWT 项 | 值 |
|---|---|
| topic | `${topic_prefix}/service/availability` |
| payload | `offline` |
| QoS | 1 |
| retain | true |

一个进程用一条连接发布所有车。MQTT 每条连接只能有一个 LWT，所以 LWT 表示整个服务在线与否，每辆车另有自己的 availability；两者都为 `online` 时实体才可用。

### 2.2 环境变量表

> 在「设置 → 同步与设置 → Home Assistant」的「通过 MQTT 接入」里修改，保存后几秒内生效。

| 变量 | 类型 | 默认值 | 约束 / 语义 |
|---|---|---|---|
| `NIO_MQTT_ENABLED` | 布尔字符串 | `"0"` | 仅当精确等于 `"1"` 时启用；其余值（包括空、`"true"`、`"0"`）视为关闭。 |
| `NIO_MQTT_URL` | URL 字符串 | 空 | 启用时必填。支持 `mqtt://host[:port]` 或 `mqtts://host[:port]`；省略端口时按 scheme 使用默认端口（1883 / 8883）。空或非法时失败关闭并记录警告。 |
| `NIO_MQTT_USERNAME` | 字符串 | 空 | 可选；空表示不发送用户名。 |
| `NIO_MQTT_PASSWORD` | 字符串 | 空 | 可选；不得记录日志；为空且 broker 需要鉴权时连接失败并按退避重试。 |
| `NIO_MQTT_TOPIC_PREFIX` | 字符串 | `"nio_mate"` | 去首尾 `/`；空或含非法字符时回退 `nio_mate`。允许字符：`A-Z a-z 0-9 _ -`，允许 `/` 分段；不得含 MQTT 通配符 `+` / `#`。变更后所有主题与 discovery 需重发。 |
| `NIO_MQTT_PUBLISH_SEC` | 整数秒 | `60` | 两次 **state** 发布之间的最小间隔；`< 10` 钳制为 `10`，`> 3600` 钳制为 `3600`；非法 / 非正数回退 `60`。事件与 discovery 不受此节流限制。首次 sample 与连接建立后的首份 state 立即发布。 |
| `NIO_MQTT_DISCOVERY_PREFIX` | 字符串 | `"homeassistant"` | Home Assistant discovery 前缀；去首尾 `/`；空字符串表示**关闭 discovery**（state / 事件照常发布）；非法字符回退默认值。 |

实现校验顺序建议：先读 `NIO_MQTT_ENABLED`（非 `1` 立即退出）→ 校验 URL → 归一化 topic / discovery prefix / publish sec → 建立连接。

---

## 3. 主题布局、Retain 与 QoS

设 `prefix = NIO_MQTT_TOPIC_PREFIX`（默认 `nio_mate`），`car = car_id`。

| 主题 | 载荷 | QoS | Retain | 发布时机 |
|---|---|---|---|---|
| `${prefix}/service/availability` | 纯文本 `online` 或 `offline` | 1 | **true** | 连接成功后发 `online`；关闭前发 `offline`；异常断线由 broker 发布 LWT `offline`。 |
| `${prefix}/cars/${car}/availability` | 纯文本 `online` 或 `offline`（**非 JSON**） | 1 | **true** | 连接成功后发 `online`；正常关闭前发 `offline` 再断开；异常断线由 broker 发布 LWT `offline`。 |
| `${prefix}/cars/${car}/state` | JSON `StatePayload`（§4.2） | 1 | **true** | 首次取得有效车况后立即发布；之后每次车况成功更新时发布，但受 `NIO_MQTT_PUBLISH_SEC` 最小间隔节流。拉取失败时若已有上次有效样本，可在节流窗口内重发一次旧样本并带 `fetch.ok=false` / `fetch.error`；无有效样本则不发布。 |
| `${prefix}/cars/${car}/events/energy_session` | JSON 事件（§4.3） | 1 | **false** | 能量会话开始 / 更新 / 结束时。 |
| `${prefix}/cars/${car}/events/geofence` | JSON 事件（§4.4） | 1 | **false** | 匹配围栏进入 / 离开时。 |
| `${prefix}/cars/${car}/events/drive` | JSON 事件（§4.5） | 1 | **false** | 行程开始 / 结束时。 |
| `${prefix}/cars/${car}/events/software_update` | JSON 事件（§4.6） | 1 | **false** | 新软件版本开始 / 结束时。 |
| `${discovery_prefix}/sensor/${unique_id}/config` | JSON discovery（§5） | 1 | **true** | 连接后、availability/state 之后发布；重连或设备元数据变化时重发；移除时发空载荷清除。 |
| `${discovery_prefix}/binary_sensor/${unique_id}/config` | JSON discovery（§5） | 1 | **true** | 同上。 |
| `${discovery_prefix}/device_tracker/${unique_id}/config` | JSON discovery（§5） | 1 | **true** | 同上。 |
| `${discovery_prefix}/image/${unique_id}/config` | JSON discovery（§5） | 1 | **true** | 同上。 |
| `${prefix}/cars/${car}/picture` | WebP 图片 | 1 | **true** | 取得车况后，图换了才再发；没有实车图时是车型图。车辆离开或关闭 MQTT 时发空载荷清除。 |

主题与规则补充：
- 所有主题均以 `/` 分层，不使用通配符字符；`car_id` 为 24 位十六进制字符串。示例订阅：`${prefix}/cars/+/state`、`${prefix}/cars/+/events/#`、`${prefix}/cars/${car}/availability`。
- **Retain 规则**：只有需要“新订阅者立即看到最新状态”的主题保留（availability、state、discovery）。所有 `events/*` **不保留**，避免重连后重放陈旧事件；事件消费者应以 QoS 1 实时接收，若需持久历史应自行落库。
- **状态节流**：`state` 按 `NIO_MQTT_PUBLISH_SEC` 节流；即使被节流跳过，也不影响下一成功拉取或事件发布。事件命中时立即发布，可与 state 发布同刻发生。
- **连接 / 重连顺序**：CONNECT（带 LWT）→ 发布 `online`（retain）→ 若已有有效 state 发布 retained state → 发布全部 retained discovery 配置。重连后重复该顺序即可幂等恢复。
- **正常关闭**：停止定时器与拉取发布钩子 → 发布 `offline`（retain，QoS 1）→ 断开连接。若进程被强杀，由 broker LWT 负责 `offline`。
- **切换车辆 / 账号 / 退出登录**：向旧 `car_id` 的 availability 发布 `offline`（retain），清除旧 `car_id` 的 discovery（向已发布的 config 主题发空载荷，retain），随后按新 `car_id` 重新执行连接后流程；若 `NIO_MQTT_ENABLED` 未启用则什么也不发。
- 普通拉取失败不把 availability 设为 `offline`（availability 表示应用对 broker 的发布能力）；失败信息体现在 `state.fetch`。
- Discovery 主题必须位于 `homeassistant` 风格下；当 `NIO_MQTT_DISCOVERY_PREFIX` 为空时完全不发 discovery，但仍发 state / events / availability。

---

## 4. JSON 载荷 Schema（`schema_version: 1`）

通用规则：
- 所有 JSON 载荷顶层必须包含 `schema_version: 1`（整数）、`car_id`（24 位十六进制）；事件另含 `event`、`at`、`published_at`。
- 字段名一律 snake_case；无值使用 JSON `null`（不要用 `0`、空字符串或省略来伪造缺失）；除本文标注可省略的字段外，字段应出现。
- 消费端必须忽略未知字段（为向后兼容的增量字段留出空间）；实现不得依赖字段顺序。
- 数值单位明确写入字段名（`_km`、`_w`、`_c`、`_sec` 等）；时间统一为 epoch ms。

### 4.1 车型状态派生参考

- `VehicleResponse.data.status` 可能来自 RVS / widget，字段可能缺省；先经过 `src/lib/vehicle.ts#extractVehicleStatus` / `coerceVehicleStatus` 归一。
- 规范化状态：`stateOfPosition({ vehicleState, chargeState })`（scripts/vehicle-log.ts 第 98-104 行）：
  - `vehicle_state === 4` -> `"swap"`；安装新软件时蔚来也返回 4，此时 `fota_status` 为 3 或 4，按停车算；刚装完时 `fota_status` 已经是 0，车辆状态还会停在 4 几分钟，前一次读数属于安装、里程表没有变的也按停车算；
  - 否则 `charge_state === 1`，或 `vehicle_state === 3` 且（`charging_power_w > 0` 或没有 `charge_state`）-> `"charging"`；
  - 否则 `vehicle_state === 1` -> `"driving"`；
  - 否则 `"parked"`。
- `vehicle_state` 标签（仅供理解，payload 存数值）：0 未知、1 行驶中、2 已驻车、3 充电中、4 换电中，`fota_status` 为 3 或 4 时是升级中（`vehicleStateLabel`）；`charge_state`：0 未充电、1 充电中、2 充电完成、3 充电故障（`chargeStateLabel`）。

### 4.2 state 载荷

主题：`${prefix}/cars/${car_id}/state`（retained，QoS 1）。

| 字段 | 类型 | 可空 | 来源 / 派生规则 |
|---|---|---|---|
| `schema_version` | int | 否 | 固定 `1`。 |
| `car_id` | string | 否 | §1.1。 |
| `name` | string \| null | 是 | 车辆名称 `NioCar.name`。 |
| `model` | string \| null | 是 | 车型 `NioCar.model`。 |
| `picture` | string \| null | 是 | 蔚来给这辆车的实车图的版本，图换了它才变；没有实车图时为 `null`。 |
| `published_at` | int ms | 否 | 实际发布时刻。 |
| `sampled_at` | int ms | 否 | `VehicleSnapshot.ts`（`src/lib/vehicle.ts#snapshotFromResponse`）：有效位置采样时间（`position_status.sample_time`）否则电量采样时间（`soc_status.sample_time`），秒转毫秒；均为空时取生成时刻。现有写入链路为 `scripts/fetch-vehicle.ts#persistVehicle`。 |
| `fetch` | object | 否 | 最近一次拉取元数据，来自 dataDir/last-fetch.json。 |
| `fetch.ok` | boolean \| null | 是 | 最近拉取是否成功；文件缺失或字段缺失为 `null`。 |
| `fetch.at` | int ms \| null | 是 | 最近拉取时间。 |
| `fetch.error` | string \| null | 是 | 最近拉取错误文本；成功为 `null`。 |
| `state` | `"driving" \| "charging" \| "parked" \| "swap"` | 否 | `stateOfPosition`（§4.1）。 |
| `state_since` | int ms \| null | 是 | 从什么时候开始是这个状态（`vehicle_states` 最近一条的 `start_at`）；还没有记录到时为 `null`。 |
| `connected` | boolean \| null | 是 | `connection_status.connected`，车辆是否联网。 |
| `awake` | boolean \| null | 是 | `connection_status.cdc_connected`，座舱是否在线。停车一段时间后为 `false`，相当于 TeslaMate 的 `asleep`。 |
| `soc` | number \| null | 是 | `data.status.soc_status.soc`（%，0–100）。 |
| `range_km` | number \| null | 是 | `soc_status.remaining_range`（标准续航，km）。 |
| `actual_range_km` | number \| null | 是 | `soc_status.remaining_actual_range`（实际续航，km）。 |
| `range_achieved_percent` | number \| null | 是 | 续航达成率（%），实际续航 ÷ 标准续航，保留一位小数。 |
| `mileage_km` | number \| null | 是 | `exterior_status.mileage`（km）。 |
| `vehicle_state` | int \| null | 是 | `exterior_status.vehicle_state` 原始枚举值。 |
| `charge_state` | int \| null | 是 | `soc_status.charge_state` 原始枚举值。 |
| `charging_power_w` | number \| null | 是 | `soc_status.charging_power`（单位 W，如 7000 = 7 kW）。 |
| `charging_voltage_v` | number \| null | 是 | `soc_status.charging_voltage`（V），电池一侧的直流电压，慢充时也是。 |
| `charging_current_a` | number \| null | 是 | `soc_status.charging_current`（A），电池一侧的直流电流。 |
| `charge_minutes_left` | number \| null | 是 | `soc_status.estimate_charge_time`（分钟）；没在充电时为 `null`。 |
| `charge_full_at` | int ms \| null | 是 | 预计充满时间，`soc_status.sample_time` 加上 `charge_minutes_left`；没在充电时为 `null`。 |
| `charge_limit_soc` | number \| null | 是 | 充到多少会停（%）：`charging_limit`，否则锁定打开（`soc_lock_status === 1`）时的 `lock_soc`，否则 `max_soc`。`lock_soc` 没有锁定时也有值，不能单独使用。 |
| `charge_energy_added_kwh` | number \| null | 是 | 正在进行或最近一次充电充入的电量（`energy_sessions`）。 |
| `battery_preheating` | boolean \| null | 是 | `heating_status.hv_batt_pre_sts > 0`。 |
| `battery_warming` | boolean \| null | 是 | `heating_status.btry_warm_up_sts > 0`。 |
| `lv_battery_front_soc` | number \| null | 是 | `lv_batt_status.lv_batt_soc_fr`（%）；只有部分车型返回。 |
| `lv_battery_rear_soc` | number \| null | 是 | `lv_batt_status.lv_batt_soc_re`（%）；只有部分车型返回。 |
| `inside_temp_c` | number \| null | 是 | `hvac_status.temperature`（°C）。 |
| `outside_temp_c` | number \| null | 是 | `hvac_status.outside_temperature`（°C）。 |
| `climate_on` | boolean \| null | 是 | `hvac_status.air_conditioner_on`；缺失为 `null`。 |
| `locked` | boolean \| null | 是 | `door_status.vehicle_lock_status === 1` 为 `true`，`=== 0` 为 `false`，否则 `null`（同 scripts/tray-panel.ts）。 |
| `open_doors` | int \| null | 是 | 六个门盖键（`door_ajar_front_left_status`、`door_ajar_front_right_status`、`door_ajar_rear_left_status`、`door_ajar_rear_right_status`、`engine_hood_ajar_status`、`tailgate_ajar_status`）中数值存在且 `!== 1` 的个数（同 `scripts/tray-panel.ts#buildTrayDashboard`）；`door_status` 缺失为 `null`。 |
| `doors` | object | 否 | 逐个门盖是否打开，每项 boolean，没有上报为 `null`：`front_left`、`front_right`、`rear_left`、`rear_right`、`hood`、`trunk`、`charge_port`（`second_charge_port_ajar_status`）。 |
| `open_windows` | int \| null | 是 | 开度大于 0 的车窗和天窗个数；一个都没有上报为 `null`。 |
| `windows` | object | 否 | 逐个车窗的开度（%，0 为关闭），没有上报或大于 100（车辆不知道）为 `null`：`front_left`、`front_right`、`rear_left`、`rear_right`、`sunroof`。 |
| `tyre_bar` | object | 否 | 四个轮胎的胎压（bar），没有上报或还没测到（0）为 `null`：`front_left`、`front_right`、`rear_left`、`rear_right`，来自 `tyre_status.*_wheel_press_bar`。 |
| `tyre_temp_c` | object | 否 | 四个轮胎的温度（°C），键同上；这个轮胎没有胎压时也为 `null`。 |
| `modes` | object | 否 | 离车模式是否打开，每项 boolean，没有上报为 `null`：`guard`（守卫，`defender_mode >= 2`）、`camping`、`pet`、`power_hold`（离车不下电）。 |
| `latitude` | number \| null | 是 | WGS-84 纬度，来自 `VehicleSnapshot.lat`（已由 `snapshotFromResponse` 做 GCJ-02 → WGS-84）；无效 GPS 为 `null`（`isValidGps`）。 |
| `longitude` | number \| null | 是 | WGS-84 经度，同上（`VehicleSnapshot.lng`）。 |
| `position_at` | int ms \| null | 是 | `position_status.sample_time` 归一为毫秒（`< 1e11` 视为秒乘 1000）；缺失或 0 为 `null`。 |
| `software_version` | string \| null | 是 | 车上正在用的版本，与写入 `positions.software_version` 的一致。平时是 `fota_status.current_version`；`fota_status` 为 6（准备下载）、7（下载）、3（等待安装）或 4（安装）时，蔚来已把新版本写进 `current_version`，车上仍是 `last_version`，所以取后者。 |
| `fota` | object | 否 | 软件更新原始摘要；`fota_status` 缺失时内部字段均为 `null`。 |
| `fota.status` | int \| null | 是 | `fota_status.fota_status`。 |
| `fota.new_version` | string \| null | 是 | 还没有装好的新版本，没有时为 `null`。 |
| `fota.last_version` | string \| null | 是 | `fota_status.last_version` 非空字符串。 |
| `fota.download_percent` | number \| null | 是 | `fota_status.download_percent`。 |
| `fota.install_percent` | number \| null | 是 | `fota_status.flash_progress / 10`（蔚来按千分之几返回），只在安装时有。 |
| `geofence` | object \| null | 是 | 当前匹配的地理围栏；无匹配或坐标无效时为 `null`。 |
| `geofence.id` | string | 否 | 匹配围栏 `GeofenceRecord.id`（`geo-<uuid>`）。 |
| `geofence.name` | string | 否 | 匹配围栏 `GeofenceRecord.name`。 |

地理围栏匹配：复用 `scripts/energy-log.ts#matchGeofence` 规则——用 `haversineMeters` 计算车辆位置到各围栏中心的距离，仅保留 `dist <= radiusM` 的候选；取距离最近者；距离相同取 `radiusM` 更小者；仍相同取 `id` 字典序更小者。匹配作用域为当前 `profile` + `vehicleId` 的 `geofences` 表记录。

示例载荷见 `fixtures/mqtt/state-example.json`。state 样例使用合成数据（§8），字段名与 `scripts/tray-panel.ts#buildTrayDashboard` 对齐，数值仅作示例（充电中、锁定、门盖关闭）。

### 4.3 能量会话事件

主题：`${prefix}/cars/${car_id}/events/energy_session`；QoS 1，retain false。

| 字段 | 类型 | 说明 |
|---|---|---|
| `schema_version` | int | `1`。 |
| `car_id` | string | §1.1。 |
| `event` | `"started" \| "updated" \| "ended"` | 生命周期：出现新的补能会话；会话字段（费用、备注、合并）更新；会话结束（`end_at` / 费用最终确定）。 |
| `at` | int ms | `session.end_at ?? session.updated_at`。 |
| `published_at` | int ms | 发布时刻。 |
| `session_ref` | string | `ref(EnergySessionRecord.id)`，24 位十六进制（§1.2）。 |
| `session` | object | 归一化会话对象，字段见下表。 |

`session` 对象（来自 `EnergySessionRecord`，去掉 `profile`、`vehicleId`、`notes`、`createdAt`；`updated_at` 保留）：

| 字段 | 类型 | 来源 / 取值 |
|---|---|---|
| `kind` | `"charge" \| "swap"` | `kind`。 |
| `source` | `"positions" \| "swap_order" \| "merged"` | `source`。 |
| `start_at` | int ms | `startAt`。 |
| `end_at` | int ms \| null | `endAt`。 |
| `duration_min` | int \| null | `durationMin`。 |
| `start_soc` | number \| null | `startSoc`（%）。 |
| `end_soc` | number \| null | `endSoc`（%）。 |
| `start_range_km` | number \| null | `startRangeKm`。 |
| `end_range_km` | number \| null | `endRangeKm`。 |
| `start_mileage` | number \| null | `startMileage`。 |
| `end_mileage` | number \| null | `endMileage`。 |
| `energy_kwh` | number \| null | `energyKwh`。 |
| `energy_source` | `"soc_delta" \| "none"` | `energySource`。 |
| `max_power_w` | number \| null | `maxPowerW`（W）。 |
| `station_name` | string \| null | `stationName`。 |
| `address` | string \| null | `address`。 |
| `lat` | number \| null | `lat`（WGS-84）。 |
| `lng` | number \| null | `lng`（WGS-84）。 |
| `geofence_id` | string \| null | `geofenceId`。 |
| `geofence_name` | string \| null | `geofenceName`。 |
| `order_no` | string \| null | `orderNo`。 |
| `order_cost` | number \| null | `orderCost`。 |
| `geofence_cost` | number \| null | `geofenceCost`。 |
| `manual_cost` | number \| null | `manualCost`。 |
| `cost` | number \| null | `cost`。 |
| `cost_source` | `"none" \| "order" \| "geofence" \| "manual"` | `costSource`。 |
| `currency` | `"CNY"` | `currency`。 |
| `confidence` | `"high" \| "medium" \| "low"` | `confidence`。 |
| `updated_at` | int ms | `updatedAt`。 |

语义与消费规则：
- `started` 在首次观察到新会话（充电或换电开始）时发布；`updated` 在会话被合并、补全里程/费用、手动改价或围栏重算后发布；`ended` 在会话关闭且最终汇总可用时发布。未知字段用 `null`。
- 消息可能因延迟或重连重发；消费端以 `session_ref` 为幂等键，`updated_at` 较新的覆盖较旧；不得仅因收到 `started` 就认为仍在进行中（应以最新事件时间为准）。
- 事件来源应为现有 `scripts/energy-log.ts` 的会话落库变化（`syncEnergyFromPositions`、订单合并、费用覆盖等）；这是新设计，TS 当前无 MQTT 发布器，因此无 TS oracle。

### 4.4 地理围栏进出事件

主题：`${prefix}/cars/${car_id}/events/geofence`；QoS 1，retain false。

| 字段 | 类型 | 说明 |
|---|---|---|
| `schema_version` | int | `1`。 |
| `car_id` | string | §1.1。 |
| `event` | `"enter" \| "leave"` | 进入或离开围栏。 |
| `at` | int ms | 触发判定所用的位置 / 评估时刻。 |
| `published_at` | int ms | 发布时刻。 |
| `geofence` | object | 进入的目标围栏或离开的围栏。 |
| `geofence.id` | string | `GeofenceRecord.id`。 |
| `geofence.name` | string | `name`。 |
| `geofence.lat` | number | 中心纬度（WGS-84）。 |
| `geofence.lng` | number | 中心经度（WGS-84）。 |
| `geofence.radius_m` | number | 半径（米）。 |
| `geofence.cost_per_kwh` | number | `costPerKwh`。 |
| `geofence.cost_per_minute` | number | `costPerMinute`。 |
| `geofence.session_fee` | number | `sessionFee`。 |
| `latitude` | number \| null | 当前车辆纬度（WGS-84）。 |
| `longitude` | number \| null | 当前车辆经度（WGS-84）。 |

判定规则：
- 使用与 `matchGeofence` 相同的距离 / 半径 / 平局规则（§4.2）。位置更新频率受 NIO 轮询影响，事件是采样级判定，不保证实时。
- 状态迁移：无匹配 -> 匹配 F：发 `enter(F)`；F -> 无匹配：发 `leave(F)`；F1 -> F2（F1 != F2）：按顺序发 `leave(F1)`、`enter(F2)`，同一 `at`；匹配结果不变不发事件。
- 围栏名称、坐标、费率变化不触发进出事件（仅用于新的 `enter` payload 与 discovery / 状态更新）。

### 4.5 行程事件

主题：`${prefix}/cars/${car_id}/events/drive`；QoS 1，retain false。

| 字段 | 类型 | 说明 |
|---|---|---|
| `schema_version` | int | `1`。 |
| `car_id` | string | §1.1。 |
| `event` | `"started" \| "ended"` | 行程开始 / 结束。 |
| `at` | int ms | `started` 为 `start_at`；`ended` 为 `end_at`。 |
| `published_at` | int ms | 发布时刻。 |
| `drive_ref` | string | `ref(DriveRecord.id)`，24 位十六进制（§1.2）。 |
| `start_at` | int ms | `startAt`。 |
| `end_at` | int ms \| null | `started` 阶段为 `null`；`ended` 为 `endAt`。 |
| `start_lat` / `start_lng` | number \| null | 起点坐标（WGS-84）。 |
| `end_lat` / `end_lng` | number \| null | 终点坐标（WGS-84）。 |
| `distance_km` | number \| null | 里程（km）；`started` 为 `null`。 |
| `duration_min` | int \| null | 时长（分钟，最小 1）；`started` 为 `null`。 |
| `start_soc` / `end_soc` | number \| null | 起止电量（%）。 |
| `start_range_km` / `end_range_km` | number \| null | 起止标准续航（km）。 |
| `start_mileage` / `end_mileage` | number \| null | 起止总里程（km）。 |
| `avg_speed_kmh` | number \| null | 平均速度（km/h）。 |
| `max_speed_kmh` | number \| null | 最大速度（km/h）。 |
| `energy_kwh` | number \| null | 估算能耗（kWh）：`(startSoc - endSoc) / 100 * usableKwh`（仅 `startSoc > endSoc`）；`usableKwh` 取车辆设置或 `DEFAULT_USABLE_KWH = 75`。 |
| `outside_temp_avg` / `inside_temp_avg` | number \| null | 行程内平均温度（°C）。 |

字段与 `DriveRecord`（scripts/vehicle-log.ts 第 21-47 行）一一对应（去掉 `profile`、`vehicleId`；`id` 变为 `drive_ref`；camelCase 转 snake_case）。`started` 可先发布已知起始字段（其余 `null`），`ended` 发布与 `ended` 记录一致的完整汇总。

行程切分规则（`buildDrives`，scripts/vehicle-log.ts 第 117-189 行）：
- 仅 `vehicle_state === 1` 的连续采样构成行驶段；出现非行驶采样即结束当前段并结算；结算要求至少 2 个行驶采样（`current.length >= 2`）；
- 相邻行驶采样间隔 `> EDGE_GAP_MS = 2 * 60 * 60 * 1000`（2 小时）时切断为新行程；
- 相邻有效 GPS 点距离 `< MIN_MOVE_METERS = 80` 米时不计入累计里程（第一段除外）；累计距离至少 `0.08 km` 或时长 `> 0` 才产生行程；
- 速度按相邻有效 GPS 点 haversine 距离 / 时间差计算；起终点与均值四舍五入保留 2 位（最大速度 1 位，`round`）。

### 4.6 软件更新事件

主题：`${prefix}/cars/${car_id}/events/software_update`；QoS 1，retain false。

| 字段 | 类型 | 说明 |
|---|---|---|
| `schema_version` | int | `1`。 |
| `car_id` | string | §1.1。 |
| `event` | `"started" \| "ended"` | 新版本开始 / 该版本区间结束。 |
| `at` | int ms | `started` 为 `start_at`；`ended` 为 `end_at`。 |
| `published_at` | int ms | 发布时刻。 |
| `update_ref` | string | `ref(SoftwareUpdateRecord.id)`，24 位十六进制（§1.2）。 |
| `version` | string | 车上正在用的版本，同 `state.software_version`。 |
| `start_at` | int ms | 该版本装好后第一次采样的时间；下载和等待安装期间仍算上一个版本。 |
| `end_at` | int ms \| null | 下一次版本变化时的采样时间；`started` 为 `null`。 |

语义与 `buildSoftwareUpdates`（scripts/vehicle-log.ts 第 216-238 行）一致：
- 版本取自 `positions.software_version`，即 `nio_core::running_version` 得出的车上正在用的版本；
- 采样版本与上一次版本不同即产生新记录，并给上一记录写 `endAt = 当前采样时间`；第一笔记录 `endAt = null`；
- `started` 在新版本首次出现时发布，`ended` 在下一次版本变化时针对上一版本发布；
- 版本为空的采样跳过，不触发事件；实时下载进度 / FOTA 状态在 `state.fota` 中体现，不单独发事件。
- 同样属于新设计（无 TS 发布器）；事件必须与 `buildSoftwareUpdates` 对同一 `positions` 序列的结果一致。

---

## 5. Home Assistant Discovery

### 5.1 主题与通用配置

- 每条 discovery 主题：`${discovery_prefix}/${component}/${unique_id}/config`，其中 `component` 为 `sensor`、`binary_sensor`、`device_tracker` 或 `image`；`unique_id = nio_mate_${car_id}_${entity}`。
- 发布参数：QoS 1，retain **true**；重连 / 元数据变更时重发（幂等）；移除车辆时向已发布主题发空载荷（retain）以清除实体。
- **所有实体的配置都必须包含** `unique_id`、`state_topic`、`availability`（服务与车辆两个主题）、`payload_available: "online"`、`availability_mode: "all"`、`payload_not_available: "offline"`、`value_template`、`device`；按实体类型包含 `device_class` / `unit_of_measurement` / `state_class` / `options` / `payload_on` / `payload_off`。
- 状态主题统一为 `${prefix}/cars/${car_id}/state`；可用性主题统一为 `${prefix}/cars/${car_id}/availability`。
- 设备块（每个实体配置重复，HA 按 `identifiers` 合并）：

```json
{
  "identifiers": ["nio_mate_<car_id>"],
  "name": "<car.name 非空则用 NioCar.name，否则 NIO Mate <car_id 前 6 位>>",
  "manufacturer": "NIO",
  "model": "<NioCar.model，已知时填写>",
  "sw_version": "<software_version，已知时填写>"
}
```

### 5.2 实体定义

| entity slug | component | name | device_class | unit | state_class / 其它 | value_template |
|---|---|---|---|---|---|---|
| `soc` | sensor | 电量 | `battery` | `%` | `measurement` | `{{ value_json.soc }}` |
| `range` | sensor | 标准续航 | `distance` | `km` | `measurement` | `{{ value_json.range_km }}` |
| `actual_range` | sensor | 实际续航 | `distance` | `km` | `measurement` | `{{ value_json.actual_range_km }}` |
| `mileage` | sensor | 总里程 | `distance` | `km` | `total_increasing` | `{{ value_json.mileage_km }}` |
| `state` | sensor | 车辆状态 | `enum` | 无 | `options: ["driving","charging","parked","swap"]` | `{{ value_json.state }}` |
| `inside_temp` | sensor | 车内温度 | `temperature` | `°C` | `measurement` | `{{ value_json.inside_temp_c }}` |
| `outside_temp` | sensor | 车外温度 | `temperature` | `°C` | `measurement` | `{{ value_json.outside_temp_c }}` |
| `charging_power` | sensor | 充电功率 | `power` | `W` | `measurement` | `{{ value_json.charging_power_w }}` |
| `geofence` | sensor | 地理围栏 | 无（名称由用户定义，不能静态枚举） | 无 | 无 | `{{ value_json.geofence.name if value_json.geofence else 'none' }}` |
| `locked` | binary_sensor | 车门锁 | `lock` | 无 | `payload_on: "ON"`（未上锁）、`payload_off: "OFF"`（已上锁），这是 HA `lock` 类的定义 | `{{ 'ON' if value_json.locked == false else ('OFF' if value_json.locked == true else none) }}` |
| `charging` | binary_sensor | 充电中 | `battery_charging` | 无 | `payload_on: "ON"`、`payload_off: "OFF"` | `{{ 'ON' if value_json.state == 'charging' else 'OFF' }}` |
| `doors_open` | binary_sensor | 门盖未关 | `door` | 无 | `payload_on: "ON"`、`payload_off: "OFF"` | `{{ none if value_json.open_doors is none else ('ON' if value_json.open_doors > 0 else 'OFF') }}` |

以下为 ADR 0022 增加的实体，模板见样例文件。标「诊断」的 `entity_category` 为 `diagnostic`。

| entity slug | component | name | 说明 |
|---|---|---|---|
| `location` | device_tracker | 位置 | 在地图上显示车辆并判断所在区域。没有 `state_topic`，从 `state` 载荷取经纬度作为属性；没有定位时停在上次的位置 |
| `state_since` | sensor | 当前状态开始时间 | `timestamp` |
| `sampled_at` | sensor | 车况时间 | `timestamp`，诊断 |
| `charging_voltage`、`charging_current` | sensor | 充电电压、充电电流 | V、A |
| `charge_minutes_left` | sensor | 充满还需 | min，没在充电时未知 |
| `charge_limit` | sensor | 充电上限 | % |
| `charge_energy_added` | sensor | 最近一次充入电量 | kWh，`total_increasing` |
| `lv_battery_front`、`lv_battery_rear` | sensor | 前、后低压电瓶 | %，诊断；车辆没有返回时不建 |
| `software_version`、`update_download`、`update_install` | sensor | 软件版本、升级下载进度、升级安装进度 | 诊断 |
| `windows_open` | binary_sensor | 车窗未关 | `window` |
| `door_front_left`、`door_front_right`、`door_rear_left`、`door_rear_right`、`hood`、`trunk` | binary_sensor | 左前门、右前门、左后门、右后门、前舱盖、尾门 | `door` |
| `charge_port` | binary_sensor | 充电口 | `opening` |
| `window_front_left`、`window_front_right`、`window_rear_left`、`window_rear_right`、`sunroof` | binary_sensor | 左前窗、右前窗、左后窗、右后窗、天窗 | `window` |
| `guard_mode`、`camping_mode`、`pet_mode`、`power_hold` | binary_sensor | 守卫模式、露营模式、宠物模式、离车不下电 | `running` |
| `climate`、`battery_preheating`、`battery_warming` | binary_sensor | 空调、电池预热、电池保温 | `running` |
| `connected`、`awake` | binary_sensor | 车辆联网、车机在线 | `connectivity`，诊断 |
| `update_available` | binary_sensor | 有新版本 | `update`，`fota.status > 0`，诊断 |
| `fetch_problem` | binary_sensor | 读取异常 | `problem`，`fetch.ok` 为 `false`，诊断 |

以下为 ADR 0058 增加的实体。

| entity slug | component | name | 说明 |
|---|---|---|---|
| `range_achieved` | sensor | 续航达成率 | % |
| `charge_full_at` | sensor | 预计充满时间 | `timestamp`，没在充电时未知 |
| `tyre_front_left`、`tyre_front_right`、`tyre_rear_left`、`tyre_rear_right` | sensor | 左前胎压、右前胎压、左后胎压、右后胎压 | `pressure`，bar；这个轮胎没有读数时不建 |
| `tyre_temp_front_left`、`tyre_temp_front_right`、`tyre_temp_rear_left`、`tyre_temp_rear_right` | sensor | 左前胎温、右前胎温、左后胎温、右后胎温 | `temperature`，°C；同上 |
| `picture` | image | 车图 | 没有 `state_topic`，图片来自 `picture` 主题 |

`icon` 和 `suggested_display_precision`（显示几位小数）按实体给出，见样例。Home Assistant 只在实体重新加入时读取小数位数，已经接入的要重启一次它才生效。

完整 58 个实体的配置见 `fixtures/mqtt/discovery-example.json`。该文件为 **fixture 封装**（非单一 MQTT 消息）：

```json
{
  "schema_version": 1,
  "car_id": "<car_id>",
  "discovery_prefix": "homeassistant",
  "topics": {
    "homeassistant/sensor/nio_mate_<car_id>_soc/config": { "...HA discovery payload..." }
  }
}
```

`topics` 的每个 key 是发布主题，value 是原样发布到该主题的 JSON 配置；`schema_version` 是 fixture 版本（当前 1）。消费方可用 `Object.entries(topics)` 逐条发布，发布参数均为 QoS 1 + retain true。

补充说明：
- 所有 `state_topic` 使用同一 retained state；HA 订阅后会得到最新样本；若某值缺失或 `null`，模板输出空/`none`，实体显示未知，不把缺失值当成 0 或关闭。
- 车辆元数据（`NioCar.name` / `model`、`software_version`）变化时，应重发受影响的 discovery 配置（`sw_version` 与设备名称）。
- availability 为 `offline` 时，HA 会将所有实体标为不可用；重新 `online` 后恢复。

---

## 6. 建议的 Home Assistant / Node-RED 消费方式

### 6.1 Home Assistant

- 在 HA 中配置 MQTT 集成指向同一个外部 broker（若使用自定义 `NIO_MQTT_DISCOVERY_PREFIX`，同步设置 HA 的 discovery prefix；默认 `homeassistant` 无需改动）。
- 启用 `NIO_MQTT_ENABLED=1` 并连接后，HA 自动发现设备 `nio_mate_<car_id>` 及 §5.2 的实体；`NIO_MQTT_ENABLED=0` 时不产生任何实体。
- 事件可直接用于自动化。示例（围栏进入）：

```yaml
automation:
  - alias: NIO Mate 进入围栏提醒
    triggers:
      - trigger: mqtt
        topic: nio_mate/cars/+/events/geofence
    conditions:
      - condition: template
        value_template: >-
          {{ trigger.payload_json.event == 'enter' and
             trigger.payload_json.geofence.name == '家附近充电站' }}
    actions:
      - action: notify.notify
        data:
          message: "车辆已进入 {{ trigger.payload_json.geofence.name }}"
```

- 能量会话事件可按 `session_ref` 汇总到 HA 辅助实体或外部存储；行程 / 软件更新事件同样订阅 `events/drive` / `events/software_update`，注意过滤 `payload.event` 并校验 `payload.car_id`。

### 6.2 Node-RED

- `mqtt in` 节点：
  - `${prefix}/cars/+/availability`：QoS 1，retain；输出 `online` / `offline` 作为设备在线状态；
  - `${prefix}/cars/+/state`：QoS 1，retain，解析为 JSON；retained 消息在订阅时立即到达，可直接初始化仪表盘；
  - `${prefix}/cars/+/events/#`：QoS 1，非 retained，解析 JSON；按 `msg.payload.event` 与 `msg.payload.car_id` 分发。
- 推荐处理：
  - 以 `car_id`（主题提取或 payload 字段）作为状态键；按 `published_at` / `sampled_at` 排序，丢弃乱序旧 state；
  - 能量会话以 `session_ref` 为主键、`session.updated_at` 新者覆盖；行程以 `drive_ref`、软件更新以 `update_ref` 去重；
  - 订阅 `availability` 处理离线，不要把 `state.fetch.ok=false` 误判成应用离线；
  - 对 `null` 值显示 `—` 或保留上次有效值，不显示为 `0`；
  - 可用 `state` 驱动 gauge（`soc`）、图表（`mileage_km` / `range_km`）、状态文本（`state`、`locked`、`charging_power_w`），用 `events/geofence` 触发通知 / 费用计算。
- 安全：Node-RED 的 MQTT 配置节点应复用 broker 的 TLS 与鉴权凭据；不要在流内打印 `NIO_MQTT_PASSWORD`。

---

## 7. 版本策略与未来实现验收

### 7.1 版本策略

- `schema_version` 当前为 `1`，出现在所有 JSON 载荷（state 与事件）顶层；availability 是纯文本，不携带版本。
- **向后兼容（`schema_version` 不变）**：新增可忽略的可选字段、新增事件类型或新主题层级下的新增主题；消费端必须忽略未知字段。
- **破坏性变更**：删除、重命名、改变类型或语义的字段 / 状态值 -> `schema_version` 加 1；主题布局破坏性变更需使用新的版本段（如 `${prefix}/v2/cars/...`）并保留 v1 主题至少一个发布周期；所有变更必须带 ADR、更新本契约与 fixtures，并更新比对 / 验收用例（docs/rust-tauri-migration-plan.md §4.8）。
- 未来首次实现 MQTT 时，应补充事件 payload 的 fixtures（至少 energy_session、geofence、drive、software_update 各一条），并纳入契约测试；state 与 discovery 的现有 fixtures 已是规范。

### 7.2 未来实现验收清单

- [ ] 默认 `NIO_MQTT_ENABLED=0` 时无网络连接、无任何发布、无 LWT、无 UI 阻塞；`NIO_MQTT_*` 未被代码读取前保持文档说明一致。
- [ ] `car_id` 与 `apps/session/account.ts#vehicleKey` 规则一致（含 `local:default` 回退）。
- [ ] CONNECT 携带 LWT（`availability` = `offline`，QoS 1，retain）；连接后发 `online`，正常关闭前发 `offline`。
- [ ] availability / state / discovery 均 retained；所有事件均非 retained；QoS 全部为 1。
- [ ] `state` 发布时间受 `NIO_MQTT_PUBLISH_SEC` 节流；事件即时发布。
- [ ] state payload 与 `fixtures/mqtt/state-example.json` 字段 / 类型 / 派生规则一致；缺失值 `null`；坐标为 WGS-84；无原始 id / token。
- [ ] discovery 主题、`unique_id`、device 块、实体与 `fixtures/mqtt/discovery-example.json` 一致；`NIO_MQTT_DISCOVERY_PREFIX` 为空时不发 discovery；移除车辆时清空 retained 配置。
- [ ] 事件 payload 字段、`ref()` 规则与 §4.3–§4.6 一致；`session_ref` / `drive_ref` / `update_ref` 不泄露原始 id。
- [ ] 重连后退避重启并幂等重发 online / state / discovery；broker 不可用不影响主流程。
- [ ] 切换车辆 / 账号时旧 `car_id` availability 置 `offline` 并清理 discovery，新 `car_id` 重新发布。

---

## 8. Fixtures 说明

- `fixtures/mqtt/state-example.json`：一份 `state` 主题载荷样例（§4.2），使用合成 `car_id = 1d04e9d8e8538f999b4f3f68`、合成时间戳与合成围栏 `geo-6f5e8d2c-1a2b-4c3d-8e9f-0a1b2c3d4e5f`；字段语义对齐 `scripts/tray-panel.ts#buildTrayDashboard`，数值为合成示例（充电中、锁定、门盖关闭），并补齐位置、FOTA 与围栏字段。时间戳仅为示例。
- `fixtures/mqtt/discovery-example.json`：§5.2 的 58 个实体的 discovery 配置封装（样例里有一个轮胎还没有读数）；所有配置使用默认 `discovery_prefix = "homeassistant"`、默认 `topic_prefix = "nio_mate"`、同一 `car_id` 与同一设备块。
- 验证：两个文件必须为合法 JSON；字段集合、类型与模板需与 §4.2、§5.2 一致；未来实现必须产出等价的 MQTT 载荷（state 逐字段一致，discovery `topics` 的 key 与配置语义一致）。
- 合成 `car_id` 复算方式：`profile = sha256("demo-user-10001")[:24] = e30fe869c1fb3f838da34042`，`car_id = sha256(profile + ":demo-vehicle-0001")[:24] = 1d04e9d8e8538f999b4f3f68`。
