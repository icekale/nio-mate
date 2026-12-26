# ADR 0007：D13 影子比对语料与确定性

> 决策：D13（影子比对语料与确定性） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

Accepted（已裁决），Phase 1 冻结。TS 在 Rust 影子比对通过前保持 oracle；比对工具已落地于 `scripts/shadow-compare.ts` / `scripts/shadow-run.ts` / `scripts/shadow-preload.ts`。

2026-12-26：闸门已通过，TypeScript 核心与比对工具已删除，结果见 [phase6-shadow-gate.md](../reports/phase6-shadow-gate.md)。`fixtures/shadow/` 的场景与预期输出保留，由 `crates/nio-shadow` 在 CI 中继续校验。以下为原裁决内容。

## Context（背景）

- Phase 3 / Phase 4 的切换闸门是同一输入下 Rust 与 TS 的落库结果、API 响应与 JSON 文件逐项一致（迁移计划 §0、§9.2）。
- TS 写路径使用 `Date.now()`、`randomUUID()`；`localDayKey()` 依赖系统本地时区（[sqlite.md](../contracts/sqlite.md) §6.1），`scripts/energy-log.ts` 另有 `SHANGHAI_OFFSET_MS = 8 * 3600 * 1000`；API / 文件含时钟与运行态字段（[http-api.md](../contracts/http-api.md) §7 的 `at`、`exportedAt`、`createdAt`、`updatedAt`、`modifiedAt`、`mtime` 与 `fetch-log` 运行时条目）。
- 只靠 TS 对 TS 自检不能证明 Rust 实现正确；D13 要求固定语料、固定环境、规范化和变异校验。
- 现有工具：`scripts/shadow-preload.ts`（固定时钟与确定性 UUID 预加载）、`scripts/shadow-run.ts`（场景回放与 canonical 快照）、`scripts/shadow-compare.ts`（规范化 / 比对 / TS oracle 启动），测试为 `scripts/shadow-compare.test.ts`；语料在 `fixtures/shadow/`，完整规则见 [shadow.md](../contracts/shadow.md)。

## Decision（决策）

1. **语料**：`fixtures/shadow/scenarios/` 下每个场景包含 `manifest.json`（`scenario`、`tz`、`now`、`description`、`scope`、`steps`、`queries`）与 `expected.json`（顶层 `scenario`、`tz`、`now`、`outputs`）。当前必需场景为 `charge-drive-charge`、`swap-order-enrichment`、`edge-cases`（含脱敏真实形态与合成边界：无效 GPS、单样本充电、重复采样、跨零点软件版本、零会话回填等）。当前比对范围覆盖 `drives`、`vehicle_states`、`software_updates`、`energy_sessions` / 费用、`energy_samples`、`geofences`、`energy_backfill_state`（以 `scripts/shadow-run.ts` 的 `SHADOW_STEP_OPS` / `SHADOW_QUERY_TYPES` 为准）；设置、`vehicle_daily`、保留策略以及 `/api/*` 与 `/data/*` 影子比对为后续 Phase 3/4 扩展项（迁移计划 §9.2）。
2. **固定 TZ**：比对只支持 `TZ=Asia/Shanghai`（`scripts/shadow-compare.ts` 与 `scripts/shadow-run.ts` 的 `SUPPORTED_TZ`，manifest 的 `tz` 必须等于该值）；子进程环境显式设置 `TZ`，保证 `localDayKey()` 等本地时区行为可复现。
3. **固定时钟与确定性 UUID（preload）**：Node 侧必须在导入任何领域模块前通过 `--import ./scripts/shadow-preload.ts` 加载预加载，并提供正整数毫秒时间戳 `NIO_SHADOW_NOW`（缺失或非法直接抛错）。预加载只覆盖两处：
   - `Date.now()` 固定返回 `NIO_SHADOW_NOW`；
   - `node:crypto` 的 `randomUUID` 替换为单调计数器生成的 RFC 4122 形状 UUID `00000000-0000-4000-8000-<12 位十进制计数>`（匹配 `geo-${randomUUID()}` 等生成 ID），并通过 `module.syncBuiltinESMExports()` 同步到 ESM 命名导出；
   - 预加载同时设置 `NIO_SHADOW_PRELOAD=1` 供工具校验已生效。`NIO_SHADOW_NOW` / `NIO_SHADOW_PRELOAD` 是测试 / 回放专用键，不属于应用配置契约（[env.md](../contracts/env.md) §8 允许列表）。
   回放使用独立临时 `NIO_DATA_DIR`（`scripts/shadow-compare.ts#runTsScenario`），避免污染真实数据目录。
4. **Volatile 字段清单**：`scripts/shadow-compare.ts` 的 `VOLATILE_FIELDS` 固定为 `createdAt`、`updatedAt`、`checkedAt`、`created_at`、`updated_at`、`checked_at`、`exportedAt`、`exported_at`，比较前在任意对象层级删除，其余字段参与比较。HTTP API 层另按 [http-api.md](../contracts/http-api.md) §7 的 volatile 字段规则归一化后再比较；新增 volatile 字段须更新清单、[shadow.md](../contracts/shadow.md) 与 fixtures。
5. **规范化与容差**：对象键按字典序、数组按确定性规则排序后比较（不修改输入）。数值中整数精确比较；小数按绝对误差容差比较，默认 `DEFAULT_FLOAT_TOLERANCE = 0.01`（`scripts/shadow-compare.ts`），可由场景 / 选项覆盖，必须为非负有限数。时间格式与取整规则以 [shadow.md](../contracts/shadow.md) 与场景 manifest 为准；时间戳、ID、状态、整数精确。
6. **变异校验**：比对工具必须证明能发现差异。`scripts/shadow-compare.test.ts` 对已知变异逐项断言失败并返回稳定 diff path：小数超出容差失败 / 容差内通过 / 整数改动精确失败，字符串变化，数组元素删除与替换，多余键与缺失键，以及 volatile 字段被剥离且输入不被修改。该变异自检纳入 CI，不能只跑 TS 对 TS 自检。
7. **Oracle 规则**：现有 TS 测试与黄金样例在 Rust 影子比对通过前是规格与 oracle；不一致即失败（除 manifest 声明的 volatile / 容差），TS 作为 oracle 直到 Rust 在 golden 语料与脱敏真实快照上影子比对通过。比对工具接口：`node --import tsx scripts/shadow-compare.ts --scenario <id|dir> [--actual <json>] [--update]`（或 `tsx` 直接运行），退出码 0 一致、1 不一致（stdout 输出 diff 数组）、2 参数 / IO 错误；`--update` 仅用于刷新 `expected.json`。
8. **快照捕获与单写者**：影子输入快照使用 SQLite online backup 或停写者 + JSON 同点复制，测试写入期间复制 / 崩溃；影子模式只读生产库或写独立影子库，遵守 [ADR 0002](0002-d6-sqlite-driver.md) 的单写者规则。
9. **变更策略**：冻结后的 volatile 清单、容差、场景 manifest、预期输出或比对规则变更需要更新 shadow 测试与 [shadow.md](../contracts/shadow.md)；属于契约级变更时按 [契约索引](../contracts/README.md) 走 ADR + 版本更新。

## Consequences（影响）

- Rust 领域实现必须可注入 / 可复现时钟与 ID，不得让真实当前时间或随机数影响比对结果；整数与字符串字段需与 TS 逐项一致，浮点保持容差内。
- TS 回放必须由工具注入 `TZ=Asia/Shanghai`、`NIO_SHADOW_NOW` 与 preload；手工运行需先设置这些环境变量，否则预加载会报错或结果不可复现。
- 影子比对成为 Phase 3 / Phase 4 的 CI 与切换闸门；在 shadow compare 通过前不得删除 TS 核心、oracle 测试或夹具，Phase 6 清理须以闸门通过为前提。
- 新发现的 volatile 字段或容差需求必须同步更新 `VOLATILE_FIELDS` / manifest / shadow 契约与相关文档；否则比对可能误报或漏报。
- 当前语料聚焦 SQLite 领域输出；API / JSON 文件级影子语料随 Phase 3/4 按 [shadow.md](../contracts/shadow.md) 扩展。

## Related（关联）

- [shadow.md](../contracts/shadow.md)、[fixtures/shadow/](../../fixtures/shadow/)
- [scripts/shadow-preload.ts](../../scripts/shadow-preload.ts)、[scripts/shadow-run.ts](../../scripts/shadow-run.ts)、[scripts/shadow-compare.ts](../../scripts/shadow-compare.ts)、[scripts/shadow-compare.test.ts](../../scripts/shadow-compare.test.ts)
- [http-api.md](../contracts/http-api.md)（§7 Volatile 字段）、[env.md](../contracts/env.md)（§8 允许列表）、[sqlite.md](../contracts/sqlite.md)（§6.1 `localDayKey`）
- [ADR 0002：D6 SQLite 驱动与并发模型](0002-d6-sqlite-driver.md)、[ADR 0005：D9 schema 语义与作用域](0005-d9-schema-semantics.md)、[ADR 0006：D10 备份范围](0006-d10-backup-scope.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§4.8、§9.1、§9.2、§13 D13）
