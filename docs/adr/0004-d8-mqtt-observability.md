# ADR 0004：D8 可观测性组件与 MQTT 契约

> 决策：D8（Postgres / Grafana / Mosquitto 与 MQTT） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

Accepted（已裁决），Phase 1 冻结。Postgres / Grafana / Mosquitto 与 MQTT 在 HEAD **均未实现**，默认关闭；MQTT 以“新设计契约（无 TS oracle）”冻结。

## Context（背景）

- 阶段 3 生态项（MQTT + Home Assistant discovery、Grafana 预置 dashboard、导入导出 / GPX 等）未进入 Phase 0（迁移计划 §2.4、§4.7）。
- 仓库 HEAD 没有任何 MQTT 实现代码，`NIO_MQTT_*` 环境变量尚未被读取，`deploy/.env.example` 与 `src/lib/env-config.ts` 也未加入（[mqtt.md](../contracts/mqtt.md) 顶部）。
- 迁移计划 §4.7 允许两条路线：在 Phase 0 补最小 TS 发布器作为 oracle，或按“新设计契约（无 TS oracle）”冻结并附完整 payload / HA discovery fixtures。D8 已按建议收敛为后者。
- 默认部署只需要 SQLite；Postgres / Grafana / Mosquitto 属于可选生态，不应成为默认依赖或阻塞核心迁移。

## Decision（决策）

1. **可选、默认关闭**：Postgres / Grafana / Mosquitto 继续作为可选组件，默认不启动、不要求配置；不引入必填依赖。若未来提供 Compose profile，必须默认不启用、不硬编码账号密码（[mqtt.md](../contracts/mqtt.md) §2.1）。
2. **外部 broker 优先**：不内置、不强制启动 Mosquitto；用户自备外部 broker。默认 `NIO_MQTT_ENABLED=0`（仅精确等于 `"1"` 启用）时不连接、不发布、不发 discovery、不注册 LWT，对主流程零影响；启用后连接失败不阻塞采集 / API / UI，按退避重连，配置错误失败关闭。
3. **MQTT 无 TS oracle**：Phase 0 不新增 MQTT TS 发布器。MQTT 按新设计契约冻结，唯一规格来源为 [mqtt.md](../contracts/mqtt.md) 与 [fixtures/mqtt/state-example.json](../../fixtures/mqtt/state-example.json)、[fixtures/mqtt/discovery-example.json](../../fixtures/mqtt/discovery-example.json)。未来任何实现（TS 或 Rust，优先 Rust Phase 4）必须逐字段匹配契约与 fixtures，而不是与 TS 实现对比。
4. **冻结要点**：主题 `${prefix}/cars/${car_id}/*`（`prefix` 默认 `nio_mate`，`car_id` 与 `apps/session/account.ts#vehicleKey` 规则一致，24 位小写十六进制）；`availability` / `state` / discovery 为 retained，事件非 retained，QoS 均为 1；所有 JSON payload 顶层 `schema_version: 1` 与 `car_id`；HA discovery 前缀默认 `homeassistant`；`NIO_MQTT_*` 未来变量表见 mqtt.md §2.2，在首次实现前不得误认为现有功能。首次实现时须同步更新 env 清单与 `deploy/.env.example`，并补齐事件 payload fixtures（energy_session / geofence / drive / software_update）。
5. **版本化规则**：
   - 向后兼容（新增可忽略可选字段、新增事件类型、新主题层级下新增主题）：`schema_version` 保持 1；
   - 破坏性字段 / 状态 / 语义变更：`schema_version` 加 1；
   - 主题布局破坏性变更：使用新版本段（如 `${prefix}/v2/cars/...`），v1 主题至少保留一个发布周期；
   - 所有契约变更均需 ADR、更新 mqtt.md 与 fixtures、更新验收 / 比对用例（[http-api.md](../contracts/http-api.md) 与迁移计划 §4.8 的通用版本策略）。
6. **无 oracle 的争议处理**：若未来实现与契约 / fixtures 不一致，以契约为准；若证实契约本身有缺陷，须通过修订 ADR + 版本策略说明 + fixtures 更新修正，不得以“对齐某个实现”为由静默偏离冻结契约。

## Consequences（影响）

- MQTT 无法用 TS 输出做影子比对；验收依靠契约测试、fixtures 与 HA 订阅实测（若 Phase 4 交付）。
- 在首次实现前，`NIO_MQTT_*` 变量与 payload 仅存在于文档，契约测试不覆盖运行时实现；任何提前启用或默认开启都会违反本 ADR。
- 默认部署保持轻量：SQLite + 单服务 Docker 拓扑，不以 Postgres / Grafana / Mosquitto 为前提。
- 事件 payload 的规范样例仍需在首次实现时补充；`schema_version` 升级与 topic 版本段并存时须保持 v1 兼容窗口。
- 迁移计划的风险 #15（MQTT 无 TS oracle）由本 ADR 的契约 + fixtures + 版本化措施控制。

## Related（关联）

- [mqtt.md](../contracts/mqtt.md)、[fixtures/mqtt/](../../fixtures/mqtt/)
- [ADR 0001：D3 侧功能去留](0001-d3-side-features.md)
- [ADR 0003：D7 legacy 部署](0003-d7-legacy-deploy.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§2.4、§4.7、§4.8、§13 D8）
