# NIO Mate 架构路线图：方案 C（React + Rust + Tauri）

> 原型目录 `poc/tauri-poc` 已从主线移除；文中引用的原型文件见 Git 历史（提交 `b059be8`）。

> 状态：已确认的长期方向，**不是当前实施任务**。
> 记录时间：2026-12-23（侧聊确认）。
> 约束：现阶段继续 TypeScript，先完成 TeslaMate 对齐与充电 / 换电补能会话模型；本文只记录决策与顺序，不启动重写。
> 实施级迁移计划（契约冻结清单、Rust workspace、Tauri 闸门、数据目录迁移、风险与工期）见 [rust-tauri-migration-plan.md](rust-tauri-migration-plan.md)，已按审阅意见修订。

## 1. 决策

长期架构采用**方案 C**：

| 层 | 现状 | 目标 |
|---|---|---|
| 前端 | React（`src/`）+ Docker 网页版（`apps/web/`） | **保留 React，UI 不动** |
| 后端 / 领域核心 | Node.js + TypeScript（`scripts/`，tsx 运行） | **改为 Rust** |
| 桌面壳 | Electron | **Tauri**（macOS WKWebView） |
| 存储 | SQLite（`node:sqlite`） | SQLite（schema 冻结后由 Rust 读写） |
| 部署 | Docker Compose（fetcher / web / session） | Rust 服务替换 fetcher / API / MQTT，保留 Docker 部署形态 |

### 选择理由（摘要）

- 常驻数据记录、统计、轮询调度和 MQTT 发布属于长期运行的后端职责，Rust 在资源占用、稳定性、并发与单二进制分发上更合适。
- Tauri 使用系统 WebView，安装体积和内存明显小于 Electron，菜单栏 / 托盘能力可满足当前需求。
- 保留 React 前端，避免推翻已有的界面与交互工作；Docker 网页版（`apps/web`）同样不需要重写。
- 保持 SQLite 与现有 API 契约，可以让 TS 与 Rust 在过渡期并行（影子模式），降低一次性重写风险。

## 2. 执行约束

1. **现阶段继续 TypeScript。** 先把 TeslaMate 对齐、充电 + 换电（`kind: charge | swap`）补能会话、地理围栏 / 电价 / 费用等做到稳定并有测试覆盖。重写不得打断进行中的功能。
2. **开始方案 C 前先冻结契约。** 冻结内容至少包括：
   - SQLite schema（表、列、主键 / 唯一键、索引、迁移版本）；
   - HTTP API（路径、方法、查询、请求体、响应 JSON、错误结构与鉴权头）；
   - MQTT 主题与 payload；
   - `.env` 变量（`NIO_*` 及兼容别名）；
   - 数据目录布局与会话加密格式：现有 **AES-256-GCM envelope 保持兼容**（`nio-session.enc`、`session.key`、`login-device.json`）。
   - 同时准备**黄金样例**（脱敏真实响应 / 数据库快照 / 预期输出）和**影子比对数据**。
3. **先做验证性原型再承诺。** 在 Tauri（macOS WKWebView）下验证：
   - NIO 登录 Cookie（`nio-account-info`）捕获；
   - 短信 / 人机验证页面；
   - 托盘面板定位、失焦隐藏、透明效果。
   - 若 WebView 登录不可行：**保留 Node / Playwright Chromium 登录 sidecar**，其余部分照常迁移。
4. **迁移顺序固定：**
   1. Rust 领域核心（`positions` → `drives` / `states` / `charging` / `swap` / 统计），先以**影子模式**运行并与 TS 结果比对；
   2. 替换 Docker 的 fetcher / API / MQTT；
   3. 最后 Electron 换 Tauri，React UI 保持不动；
   4. 杂项功能（福利 / 盲盒 / 签到 / 股票等）单独评估：保留 sidecar 还是后迁。
5. **数据目录迁移：** Tauri 的 identifier / userData 路径与 Electron 不同，需要再写一次旧目录与数据库的兼容迁移（沿用改名时的 `nio-dash-plus → nio-mate` 迁移经验）。

## 3. 路线图

### Phase 0 — 已完成（TypeScript，2026-12-24）

- TeslaMate 对齐阶段 1（`040b461`）：数据底座（`positions`、`drives`、`vehicle_states`、`software_updates`、`car_settings`、`global_settings`）与 API。
- TeslaMate 对齐阶段 2（`44b97a2`）：统一补能会话（`energy_sessions`，`kind: charge | swap`）、充电明细采样（`energy_samples`）、地理围栏（`geofences`）与电价 / 费用、Docker 网页页面。
- Phase 0 收口（`7c3dbf0`）：复审遗留 7 项修复（回填指纹 `energy_backfill_state`、换电订单异常隔离、网页端错误路径与父窗口导航）、app-server 路由 / 签名 / 网页模块测试补齐；27 个测试文件 / 167 个用例全绿。D9 表命名按阶段 2 落盘实现裁决；D8 收敛为可选、默认关闭。
- 后续对齐项（阶段 3，按 D8 处理）：MQTT、Grafana、导入导出、多语言 / PWA 等（按原对齐文档推进）。
- 目标已达成：接口与行为稳定、测试全绿、契约可冻结；下一步 Phase 1 契约冻结。

### Phase 1 — 契约产物已产出（`4291f72`，2026-12-24，待评审）

- `docs/contracts/`（SQLite/DDL、HTTP API/OpenAPI、env/schema、files/scope、session-format、external-apis、desktop-ipc、mqtt、shadow）+ `docs/adr/0001–0007`（D3/D6/D7/D8/D9/D10/D13 裁决）+ `fixtures/`（会话/通知/MQTT/影子场景）。
- Phase 2 决策草案（均 Proposed，未裁决）：`docs/adr/0008–0013`（D1 登录 / D1 sidecar 预算 / D2 origin / D4 打包签名 / D5 identifier 与数据迁移 / F1 通知点击降级）；验证矩阵与证据见 `poc/tauri-poc/REPORT.md`、`poc/tauri-poc/evidence/results.json`。
- 影子比对工具：`scripts/shadow-compare.ts`（固定 `TZ=Asia/Shanghai` + `NIO_SHADOW_NOW` preload、canonical 快照、浮点容差、变异校验）+ 三个场景语料 + 测试。
- 代码落地：`PRAGMA user_version = 1` 幂等迁移与连接 pragma、作用域 canonical key（legacy `account` 目录兼容读取）、空字符串归一。
- 契约测试守卫：SQLite DDL 对照、OpenAPI 路由漂移、env 扫描覆盖、作用域、会话向量、通知 payload、影子变异校验；当前 34 个测试文件 / 221 个用例。
- 待办：人工评审契约文档；真实脱敏生产库干跑与 `account` → `default` 一次性迁移脚本（后续 Phase 3/4 前）；Phase 2 POC 可并行启动。

### Phase 2 — Tauri 验证性原型

- 最小 Tauri 应用：macOS WKWebView 下测试 NIO 登录流程（Cookie、短信、人机验证）。
- 测试托盘面板：定位、失焦隐藏、透明 / 毛玻璃效果。
- **决策闸门**：WebView 登录是否可行 → 可行则全 Tauri；不可行则保留 Node/Playwright Chromium 登录 sidecar。

### Phase 3 — Rust 领域核心（影子模式）

- 实现 `positions` → `drives` / `vehicle_states` / `energy_sessions`（`kind: charge | swap`）/ `energy_samples` / `geofences` / 统计。
- 与 TypeScript 并行运行，比对结果一致后再切换读路径。
- 覆盖多账号 / 多车（`profile` + `vehicle_id`）隔离与保留策略。

### Phase 4 — 替换 Docker 后端

- Rust 接管 fetcher / API / MQTT 发布；保留现有 Docker Compose 部署形态与数据卷。
- 兼容现有 `.env`、数据目录与会话加密格式。

### Phase 5 — Electron → Tauri

- 桌面壳切换为 Tauri，React 前端不变。
- 数据目录兼容迁移：从 Electron `userData`（`nio-mate`）迁移到 Tauri 路径，并迁移 SQLite 数据库。
- 杂项功能（福利 / 盲盒 / 签到 / 股票等）按 Phase 2 决策结果选择 sidecar 或后续迁移。

## 4. 非目标（现阶段）

- 不在当前阶段启动任何 Rust / Tauri 代码重写。
- 不在契约冻结前改动数据库表结构或 API 形状（新增字段需评估兼容性）。
- 不因为路线图而降低现有 TypeScript 功能的质量与测试覆盖。
