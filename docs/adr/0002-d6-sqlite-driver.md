# ADR 0002：D6 SQLite 驱动与并发模型

> 决策：D6（SQLite 驱动与并发模型） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

Accepted（已裁决），Phase 1 冻结；Rust 实现于 Phase 3 的 `nio-store` 落地，切换生产写路径在 Phase 4。

## Context（背景）

- 当前 TypeScript 通过 Node 22 内置 `node:sqlite` 访问 `<base>/nio-mate.db`（`scripts/analytics-store.ts`），连接 pragma 为 `journal_mode = WAL`、`synchronous = NORMAL`、`foreign_keys = ON`、`busy_timeout = 5000`；schema 版本为 `SCHEMA_VERSION = 1`，持久化在 `PRAGMA user_version`。
- 迁移计划 §3.5 规定**单一写者**：同一数据目录同一时间只允许一个进程写 JSON / SQLite；TS 与 Rust 不得同时写生产库，影子模式只读生产库或写独立影子库。
- 迁移计划 §3.6 建议 SQLite 驱动优先 `rusqlite`（bundled），备选 `sqlx`；`rusqlite` 的同步 API 与 `node:sqlite` 行为最接近，且 bundled SQLite 便于单二进制分发与固定版本。
- [sqlite.md](../contracts/sqlite.md) 已冻结连接 pragma、迁移矩阵、版本策略、保留策略与快照要求；任何实现都必须满足该契约。

## Decision（决策）

1. **驱动**：Rust 侧使用 `rusqlite`（启用 `bundled` 特性，内置 SQLite），归属 `nio-store` crate。
2. **并发模型**：专用写线程 + 有界写队列（单写者线程模型）；所有写事务提交给该线程串行执行。读操作使用共享只读连接或读连接池。禁止多线程或多进程直接写同一 `nio-mate.db`。
3. **连接 pragma**：与 [sqlite.md](../contracts/sqlite.md) §1.2 保持一致——`PRAGMA journal_mode = WAL`、`PRAGMA synchronous = NORMAL`、`PRAGMA foreign_keys = ON`、`PRAGMA busy_timeout = 5000`。WAL 作为持久化设置；v1 依赖 SQLite 默认 auto-checkpoint，不新增手动 checkpoint 或后台任务（需要时另立 ADR）。
4. **Schema 版本与迁移**：以 `PRAGMA user_version` 为唯一版本标记，当前 `SCHEMA_VERSION = 1`。空库、v0 `nio-mate.db`、旧 `nio-dash.db` 三个起点按 [sqlite.md](../contracts/sqlite.md) §2.2 走幂等的 `CREATE ... IF NOT EXISTS`（建表 / 校验）+ 版本戳；`user_version > 1` 绝不降级，仅告警。后续任何 schema 变更按 §2.3 执行：ADR + 递增版本 + 幂等迁移 `N → N+1` + 影子测试与契约测试更新 + 同步 `sqlite.md` / `sqlite.ddl.sql`。禁止继续依赖 `IF NOT EXISTS` 给旧库补列。
5. **单写者规则与 TS 影子模式**：同一数据目录同一时间只有一个写者。TS 与 Rust 不得同时写生产库；Rust 影子模式只读生产库（只读连接 / 快照副本）或写独立影子库；影子比对在独立临时 `NIO_DATA_DIR` 中运行（见 [ADR 0007](0007-d13-shadow-corpus.md)）。
6. **显式事务**：多语句写操作必须包在显式事务中，异常回滚；TS 已有的 `SAVEPOINT` 隔离语义（如换电订单单条回滚）在 Rust 中等价保留。
7. **备选 `sqlx`**：仅在 `rusqlite` 无法满足明确需求（例如需要异步连接池）时，经新 ADR 切换；切换后仍须遵守本 ADR 的连接 pragma、迁移、单写者与影子比对契约，不得改变 `user_version` / DDL / 可观察行为。
8. **快照与备份**：数据库复制 / 备份遵循 [files.md](../contracts/files.md) §8——`VACUUM INTO` 在线一致快照（生成后 `PRAGMA integrity_check`）或停写者复制 `nio-mate.db` + `-wal` + `-shm` 同一时刻集合；`/api/backup` v1 白名单不变（见 [ADR 0006](0006-d10-backup-scope.md)）。

## Consequences（影响）

- 写操作串行化；高并发写入会排队并可能触及 `busy_timeout = 5000` 上限，需要指标与错误日志；WAL 下读不阻塞写。
- Rust 服务采用 async HTTP（`axum` / `tokio`）时，写请求经 channel 交给写线程，调用方需处理队列背压与超时。
- `recordVehicleLog` 的“每次采样全量重建 `drives` / `vehicle_states` / `software_updates`”在 Rust 中改为批量 / 增量重算时，必须保持与 TS 逐行一致（影子比对门禁）。
- bundled SQLite 固定版本，降低跨平台差异；升级 SQLite 版本需回归契约测试与影子测试。
- 禁止 TS 与 Rust 同时运行写路径；切换与回滚期间依赖 ADR 0006 的停写者快照与锁约定。
- 未来改用 `sqlx` 或引入手动 checkpoint / WAL 上限调整都需要新 ADR，不得静默变更。

## Related（关联）

- [sqlite.md](../contracts/sqlite.md)、[sqlite.ddl.sql](../contracts/sqlite.ddl.sql)
- [scope.md](../contracts/scope.md)、[files.md](../contracts/files.md)（§8 快照与回滚）
- [ADR 0005：D9 schema 语义与作用域](0005-d9-schema-semantics.md)
- [ADR 0006：D10 备份范围](0006-d10-backup-scope.md)
- [ADR 0007：D13 影子比对语料与确定性](0007-d13-shadow-corpus.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§1.3、§3.5、§3.6、§8.1、§13 D6）
