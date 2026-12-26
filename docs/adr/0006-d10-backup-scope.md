# ADR 0006：D10 备份范围

> 决策：D10（备份范围） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

部分由 [ADR 0014](0014-backup-v2-database.md) 取代：备份包 v2 包含当前车辆的数据库内容。

Accepted（已裁决），Phase 1 冻结。JSON 备份包 v1 保持兼容不变；SQLite / 会话完整快照作为独立流程落地。

## Context（背景）

- `/api/backup` 由 `scripts/app-server.ts` 的 `backupTargets()`、`readBackupBundle()`、`restoreBackupBundle()` 实现：格式 `{ ok: true, format: "nio-mate-backup", version: 1, exportedAt, files }`；GET 按当前活动会话解析 18 个 JSON 文件，单文件 `<= 20_000_000` 字节才纳入；POST 请求体上限 `20_000_000` 字节（`readBodyLimited`）；恢复只接受白名单键，未知键跳过（[files.md](../contracts/files.md) §7）。
- v1 不包含 `nio-mate.db`（及 `-wal` / `-shm`）、`config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`vehicle-photos/`、`stock-watch.json`、`vehicle-alerts.json`、`auth-slots.json` 等（[files.md](../contracts/files.md) §7.2）。
- 迁移、schema 升级、TS → Rust 切换与回滚都需要完整 SQLite 与会话 / 配置快照；迁移计划 §8.4 要求明确备份 / 回滚流程。D10 需在 Phase 1 裁决是否把 SQLite 与会话纳入 `/api/backup`。

## Decision（决策）

1. **保持 `nio-mate-backup` v1 不变**：`format` / `version: 1`、18 个 JSON 白名单（`vehicle.json`、`history.json`、`last-fetch.json`、`change.json`、`last-fetch-change.json`、`change-ledger.json`、`change-ledger-state.json`、`checkin.json`、`checkin-history.json`、`last-fetch-checkin.json`、`welfare.json`、`daily.json`、`daily-history.json`、`journey.json`、`journey-history.json`、`power.json`、`card-layout.json`、`fetch-log.json`）、20MB 上限（GET 每文件 `20_000_000` 字节；POST 总请求体 `20_000_000` 字节）、GET / POST 响应与恢复行为均兼容冻结。
2. **不纳入 v1 JSON 备份包**：SQLite（`nio-mate.db`）、`config.env`、会话 / 密钥 / 设备标识、照片、`stock-watch.json`、`vehicle-alerts.json`、`auth-slots.json` 不加入 v1 白名单。
3. **不破坏旧备份**：既有 v1 包继续可导入；恢复不校验入参 `format` / `version` 的现状由 [files.md](../contracts/files.md) §7.1 记录，不借此改变白名单语义。若未来需要调整白名单，必须递增 `version`（如 v2）并保留 v1 读取兼容，同时新增 ADR；不得静默改变 v1 含义。
4. **SQLite / 会话完整快照独立处理**：按 [files.md](../contracts/files.md) §8 记录，不属于 `/api/backup`：
   - 二选一：`VACUUM INTO '<backup>/nio-mate-<timestamp>.db'` 生成在线一致快照（SQLite 3.27+，生成后执行 `PRAGMA integrity_check`），或停止所有写者后在同一时刻复制 `nio-mate.db`、`nio-mate.db-wal`、`nio-mate.db-shm` 三件套（缺一不可，不可混用不同时刻文件）；
   - 同一时刻保存 `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`data/`、`profiles/`（含 `vehicle-photos/`）与旧二进制版本号；`nio-session.enc` 与 `session.key` 必须成对恢复；
   - 每次 schema 迁移、TS → Rust 切换或回滚前必须执行该流程，并遵守单写者（[ADR 0002](0002-d6-sqlite-driver.md)）。
5. **回滚步骤**：按 [files.md](../contracts/files.md) §8.3 执行——停写者并保留现场 → 恢复 SQLite 并校验 → 恢复 JSON / 配置 / 会话 → 恢复旧二进制 / 版本 → 验证 `/health`、作用域可见性（`local` / `default` / 旧 `account`）、登录与任务 → 保持单写者与向后兼容增量迁移。
6. **非白名单文件的用户备份**：`stock-watch.json`、`vehicle-alerts.json`、`auth-slots.json`、照片等是否进入用户级备份属于单独变更，必须走新 ADR / 版本递增，不与 v1 混用。

## Consequences（影响）

- `/api/backup` 只适合 JSON 快照迁移 / 恢复，不能单独重建历史与补能数据库；运维与迁移文档必须同时给出 §8 完整快照流程。
- 旧版本客户端与已有 v1 包保持兼容；未来扩展只能以新版本并存方式提供。
- `VACUUM INTO` 目标文件必须不存在，且迁移前仍应停写者或确认无长事务；停写者复制缺 `-wal` / `-shm` 或混用时刻会导致数据不一致。
- `session.key` 与密文必须成对备份 / 恢复：桌面 `loadOrCreateLocalKey` 在 key 缺失时重建、Docker `AccountStore` 在密钥不匹配时报错（[files.md](../contracts/files.md) §7、§8.3、[session-format.md](../contracts/session-format.md)）。
- 备份流程与 schema 版本策略（[ADR 0005](0005-d9-schema-semantics.md)）、单写者（[ADR 0002](0002-d6-sqlite-driver.md)）联动。

## Related（关联）

- [files.md](../contracts/files.md)（§7 备份包与 D10、§8 完整 SQLite 快照与迁移回滚）
- [http-api.md](../contracts/http-api.md)（`/api/backup` 路由）
- [session-format.md](../contracts/session-format.md)
- [ADR 0002：D6 SQLite 驱动与并发模型](0002-d6-sqlite-driver.md)
- [ADR 0005：D9 schema 语义与作用域](0005-d9-schema-semantics.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§4.4、§8.4、§13 D10）
