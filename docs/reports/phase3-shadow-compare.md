# Phase 3 影子比对与收尾报告

> 状态：Phase 3（Rust 领域核心，影子模式）代码侧完成，生产脱敏库实跑待人工提供数据。
> 分支：`feat/rust-core`（独立 worktree `/Users/kale/NIO-Mate-core`）。
> 关联：[rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md) §5 Phase 3、[shadow.md](../contracts/shadow.md)、[scope.md](../contracts/scope.md)、[sqlite.md](../contracts/sqlite.md)。

## 1. 实现范围

- `nio-core`：作用域规范化、注入偏移的本地日期（`localDayKey` / `startOfLocalDay` / `dayBoundsFromKey`）、
  `stateOfPosition`、`buildDrives`、`buildStates`、`buildSoftwareUpdates`、haversine、充电 / 换电分段、
  围栏匹配、电价 / 费用优先级与舍入规则。
- `nio-store`：schema v1 连接 pragma / 迁移 / 旧库复制；车辆日志仓储（`positions` / `drives` /
  `vehicle_states` / `software_updates` / `getDriveDetail`）；补能仓储（围栏创建 / 列表、位置同步与
  `from` 前驱回溯、订单换电同步与临时会话合并、手动费用覆盖、费用重算、会话列表 / 详情 / 汇总、
  回填标记）；订单、设置、签到、通知、快照汇总与 7 / 90 天保留策略；`account` → `default` 作用域
  干跑 / 回填 CLI。
- `nio-shadow`：重放 §2.1 全部写步骤（`recordVehicleLog` / `recordOrdersToDb` / `createGeofence` /
  `syncEnergyFromPositions` / `syncSwapOrdersFromDb` / `ensureEnergyBackfilled` / `overrideEnergyCost`），
  输出 §2.2 全部查询类型；新增 `db-snapshot` 用于已有 SQLite 副本的双端快照比对。
- `scripts/shadow-db-compare.ts`：脱敏库副本的 TS oracle vs Rust 快照比对脚本。

## 2. 影子基线比对结果

TS oracle 与 Rust 实现使用同一 manifest，在独立临时数据目录重放；整数精确比较，浮点容差 `0.01`，
`createdAt` / `updatedAt` / `checkedAt` 等 volatile 字段按契约剥离，数组按稳定键规范化。

| 场景 | 输出数 | 结果 |
|---|---|---|
| `charge-drive-charge` | 11 | `shadow compare OK` |
| `edge-cases` | 11（含零作用域回填 `zeroSessions` / `zeroSummary` / `zeroBackfill`） | `shadow compare OK` |
| `swap-order-enrichment` | 8 | `shadow compare OK` |

复现命令（不再需要 `--only-outputs`，Rust 已输出全部查询）：

```bash
for s in charge-drive-charge edge-cases swap-order-enrichment; do
  cargo run -q -p nio-shadow -- "fixtures/shadow/scenarios/$s/manifest.json" "/tmp/rust-$s.json"
  node --import tsx scripts/shadow-compare.ts --scenario "$s" --actual "/tmp/rust-$s.json"
done
```

## 3. 测试与 CI

- `cargo fmt --all -- --check`：通过
- `cargo clippy --all-targets -- -D warnings`：通过
- `cargo test`：37 passed / 0 failed
  - `nio-core`：13 个单元测试 + 5 个边界测试 + 2 个影子测试
  - `nio-store`：`store` 5、`energy` 4、`phase3` 3、`scope_migration` 2、`isolation` 1
  - `nio-shadow`：夹具回归 2（三场景逐字段比对，包含回填查询）
- `npm run typecheck`：通过
- `npm test`：222 passed / 0 failed
- CI：`.github/workflows/ci.yml` 新增 `rust` job（fmt / clippy / test）

覆盖的边界与隔离：空数据、单点、非法 GPS、缺失字段、重复采样、2 小时 / 30 分钟 / 80 米阈值、
跨零点本地日键、多账号 / 多车作用域隔离、`account` → `default` 回填冲突与幂等性。

## 4. 性能基线

命令：`cargo run --release -p nio-store --example phase3_perf`（本地 macOS release 构建，单次采样，仅作基线参考）。

| 项目 | 数值 |
|---|---|
| 位置数 | 20,000 |
| 能量全量同步（`sync_energy_from_positions` 无 `from`） | 75 ms，278 个会话 / 6,672 个采样 |
| 能量增量同步（`from` = 末尾 200 个位置） | 2 ms，3 个会话 / 72 个采样 |
| 单条位置写入 + 派生重建（`record_vehicle_log`） | 8 ms |
| 快照保留策略（30,000 条快照，覆盖 120 天） | 32 ms，聚合 31 天 / 删除旧行 7,500 / 去重 20,666 |

## 5. 脱敏生产库干跑

已提供工具并在合成数据库上验证通过（`shadow db compare OK: p1/v1`）：

```bash
# 1. 作用域回填干跑（不写入；有冲突时 --apply 会拒绝并返回非零）
cargo run -q -p nio-store --bin scope-migrate -- /tmp/sanitized/nio-mate.db

# 2. 双端快照比对（Rust db-snapshot 与 TS oracle 比对；只读临时副本）
cargo run -q -p nio-shadow --bin db-snapshot -- /tmp/sanitized/nio-mate.db <profile> <vehicleId> /tmp/rust-db.json
node --import tsx scripts/shadow-db-compare.ts --db /tmp/sanitized/nio-mate.db \
  --profile <profile> --vehicle-id <vehicleId> --actual /tmp/rust-db.json
```

待人工提供脱敏生产库副本后执行；`--apply` 前请先备份并确认干跑报告无冲突。

## 6. Phase 3 出口核对

| 出口项 | 状态 |
|---|---|
| 黄金样例 + 影子比对 | 通过（3 个场景全量输出一致） |
| 无生产写路径 | 通过（Store 只写临时目录；工具只操作副本） |
| `cargo test` / clippy | 通过 |
| 比对报告入库 | 通过（本文件） |
| 生产脱敏快照比对 | 工具与合成库验证通过；真实脱敏库待人工提供 |
| 作用域回填干跑 | `scope-migrate` 干跑 / 应用 / 冲突拒绝 / 幂等测试通过 |

已知边界：本地日期使用注入的固定 UTC 偏移（契约 `TZ=Asia/Shanghai`，无 DST）；`notifications` 保持全局归属
（契约明确例外）；保留策略只覆盖 `vehicle_snapshots` / `vehicle_daily`（`positions` 保留规则未在 Phase 1 冻结）。
