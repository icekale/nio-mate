# ADR 0005：D9 schema 语义与作用域规范化

> 决策：D9（数据 schema 语义与阶段 2 字段） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

Accepted（已裁决并落盘），Phase 1 写入契约并冻结。基线为阶段 2（`44b97a2`）与 Phase 0 收口（`7c3dbf0`）的落盘实现。

## Context（背景）

- 阶段 2 已合入 `energy_sessions`（`kind: charge | swap`）、`energy_samples`、`geofences`；Phase 0 收口新增 `energy_backfill_state`（迁移计划 §2.3、§2.4）。早期 TeslaMate 风格的 `charging_processes` / `charges` / `addresses` 未采用。
- 阶段 1 的 `vehicle_states` 语义与 TeslaMate 的 `online` / `asleep` / `offline` 不同；`positions` 是否补速度 / 海拔 / 充电明细字段、`drives` 切分阈值、`PRAGMA user_version` 与 `positions` 保留策略均待 Phase 1 冻结。
- 作用域混用：文件目录 fallback 使用 `account`，SQLite / API 使用 `default`，无登录使用 `local`；[sqlite.md](../contracts/sqlite.md) 与 [scope.md](../contracts/scope.md) 已给出规范化规则与旧目录兼容读取。
- D9 截止 Phase 1，契约落点为 [sqlite.md](../contracts/sqlite.md)、[sqlite.ddl.sql](../contracts/sqlite.ddl.sql)、[scope.md](../contracts/scope.md)。

## Decision（决策）

1. **表名与 schema**：采用落盘表名 `energy_sessions`、`energy_samples`、`geofences` 以及收口新增的 `energy_backfill_state`；**不保留** `charging_processes` / `charges` / `addresses`。全部 15 张表的列顺序、类型、NOT NULL、默认值、PK / UNIQUE / 部分唯一索引与语义以 [sqlite.ddl.sql](../contracts/sqlite.ddl.sql) 和 [sqlite.md](../contracts/sqlite.md) 为准（含 `energy_sessions.kind` / `source` / `cost_source` / `confidence` / `order_no`、`energy_samples`、`geofences` 与回填指纹）。所有新表继续 `CREATE TABLE IF NOT EXISTS`。
2. **版本**：`PRAGMA user_version = 1`，实现常量 `SCHEMA_VERSION = 1`（`scripts/analytics-store.ts`）。空库、现有 v0 `nio-mate.db`、旧 `nio-dash.db` 三个起点走幂等 v0 → v1（建表 / 校验 + 版本戳），`user_version > 1` 不降级；任何 schema 变更按 [sqlite.md](../contracts/sqlite.md) §2.3 执行（ADR + 版本递增 + 迁移 + 影子测试 + 更新契约与 DDL）。
3. **`vehicle_states` 语义**：状态取值为 `driving` / `charging` / `parked` / `swap`，由 `stateOfPosition`（`scripts/vehicle-log.ts`）按优先级映射：
   - `vehicleState === 4` → `swap`；
   - 否则 `chargeState === 1 || vehicleState === 3` → `charging`（由 [ADR 0018](0018-trips-from-odometer.md) 修订）；
   - 否则 `vehicleState === 1` → `driving`；
   - 其余 → `parked`。

   不采用 TeslaMate 的 `online` / `asleep` / `offline`。
4. **`positions` 字段**：v1 保持现有字段不变——`profile`、`vehicle_id`、`sampled_at`、`lat`、`lng`、`soc`、`range_km`、`actual_range_km`、`mileage`、`vehicle_state`、`charge_state`、`charging_power_w`、`inside_temp`、`outside_temp`、`software_version`。暂不新增速度 / 海拔 / 电压 / 电流 / 相数 / 充入电量等字段（速度由 `drives` 通过 GPS 位移与采样间隔估算）。
5. **`positions` 保留策略**：v1 **不自动清理**，全部原始采样长期保留；仅 `vehicle_snapshots` 执行 7 / 90 天保留策略并聚合到 `vehicle_daily`（[sqlite.md](../contracts/sqlite.md) §6）。任何对 `positions` 的裁剪、降采样或按 7 / 90 天聚合都必须另立 ADR，并走版本与影子测试更新流程。
6. **作用域 canonical key**：`profile = login?.profile || "local"`，`vehicleId = login?.vehicleId || "default"`（`scripts/scope.ts`：`LOCAL_PROFILE = "local"`、`DEFAULT_VEHICLE = "default"`、`vehicleDirName()`；`scripts/paths.ts#getDataDir()` 经 `resolveVehicleDataDir()` 解析）。
   - `account` 仅作为 `LEGACY_VEHICLE_DIR = "account"` 文件目录兼容回退：有会话但无 `vehicleId` 时，canonical `profiles/<profile>/default` 不存在且旧 `profiles/<profile>/account` 存在则继续读写旧目录，**不自动改名**；两者同时存在时 canonical 优先；不自动合并或删除旧目录。
   - `account` 不得作为新作用域值写入 SQLite、API 或新代码；`local` 仅用于无 profile，`default` 仅用于有 profile 但未选车，禁止混用（详见 [scope.md](../contracts/scope.md) §4-§5）。
   - `notifications` 在 v1 保持全局表、无 `profile` / `vehicle_id`，是已记录例外；按作用域隔离属于 schema 变更，需 ADR。
7. **已冻结的派生阈值**：`drives` 切分阈值 `MIN_MOVE_METERS = 80` m、`distanceKm >= 0.08` km、`EDGE_GAP_MS = 2h`，能量估算默认 `DEFAULT_USABLE_KWH = 75`（`scripts/vehicle-log.ts`）；补能分段 / 费用公式 / 回填指纹以 [sqlite.md](../contracts/sqlite.md) 为准。

## Consequences（影响）

- Rust `nio-store` 必须实现 15 张表与 `user_version = 1`，不得沿用 TeslaMate 命名或状态语义；影子比对须覆盖 `local` / `default` / 旧 `account` 行与文件。
- 旧用户的 `profiles/<profile>/account/` 保持可读可写，升级后不丢失；一次性归一到 `default` 是未来 `migrate` 子命令 / 维护任务，需停写者 + 备份（[scope.md](../contracts/scope.md) §6），不是自动行为。
- `positions` 无自动清理，长期库体积会增长；在大历史库上的性能、备份与回填耗时需在 Phase 3 基线测试中评估；引入保留策略前不能假设会自动清理。
- `notifications` 保持全局，统计不按 profile 过滤；按车辆 / 账号隔离需要新增列与回填设计。
- 任何列 / 索引 / 语义变更都触发 `scripts/sqlite-contract.test.ts`、影子测试与契约文档更新。

## Related（关联）

- [sqlite.md](../contracts/sqlite.md)、[sqlite.ddl.sql](../contracts/sqlite.ddl.sql)、[scope.md](../contracts/scope.md)、[files.md](../contracts/files.md)
- [ADR 0002：D6 SQLite 驱动与并发模型](0002-d6-sqlite-driver.md)
- [ADR 0006：D10 备份范围](0006-d10-backup-scope.md)
- [ADR 0007：D13 影子比对语料与确定性](0007-d13-shadow-corpus.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§2.3、§2.4、§4.1、§8.1、§13 D9）
