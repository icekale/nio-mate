# NIO Mate 对齐 TeslaMate 方案

目标：在保留 NIO Mate 现有 Docker / Electron / NIO API 能力的前提下，按 TeslaMate 的领域模型、数据记录方式、可视化与外设集成能力做全面对齐。

参考对象：teslamate-org/teslamate（Elixir / Phoenix LiveView / Postgres / Grafana / MQTT，AGPL-3.0-or-later）。

## 1. 许可证与归属

- TeslaMate 采用 **AGPL-3.0-or-later**，并包含 NOTICE 附加条款（保留 NOTICE、修改版本须明确标注、不得冒充原项目）和独立商标政策（不得使用 TeslaMate 名称/标识误导）。
- NIO Mate 已切换为 **AGPL-3.0-or-later**，保留基于 real3841/NIO-Dash（MIT）部分的原版权声明，见根目录 `LICENSE`、`NOTICE`。
- 若后续直接复用 TeslaMate 的代码、Grafana 仪表盘、图标或文档片段，必须：
  1. 保留 TeslaMate 的 NOTICE 与版权信息；
  2. 在对应文件或提交中明确标注「modified from TeslaMate」；
  3. 不使用 TeslaMate 作为产品名、镜像名或域名，不暗示官方关联；
  4. 继续以 AGPL-3.0-or-later 分发，包括 Docker 网络服务场景。

## 2. TeslaMate 架构拆解

| 层 | TeslaMate | 说明 |
|---|---|---|
| 应用 | Elixir + Phoenix LiveView | 实时服务端渲染、车况/设置页、登录、地理围栏、导入 |
| 采集 | Tesla API + streaming | 高频驾驶数据、休眠管理、token 刷新 |
| 存储 | Postgres | positions / drives / charging_processes / charges / states / updates / geofences / addresses / settings / tokens / import_* |
| 可视化 | Grafana + 预置 dashboard JSON | battery-health、charges、drives、efficiency、timeline、trip、vampire-drain 等 20 个左右 |
| 集成 | Mosquitto MQTT | `teslamate/cars/$car_id/*` 状态发布、Home Assistant discovery |
| 部署 | Docker Compose 四容器 | app、database、grafana、mosquitto |
| 国际化 | gettext 多语言 + 主题模式 | 20 种语言，light/dark/system |

### 核心数据模型（对齐目标）

- `cars`：车辆基础信息、VIN、车型、显示名
- `car_settings`：休眠、流式采集、LFP、可用容量等
- `global_settings`：单位、语言、主题、Grafana URL、首选续航口径
- `positions`：时间、经纬度、速度、功率、SOC、续航、温度、海拔等原始采样
- `drives`：起止时间、起终位置/地址/围栏、里程、时长、最高速度、温度、海拔升降
- `charging_processes`：充电起止、起终 SOC/续航、充入/消耗电量、时长、位置、费用
- `charges`：充电过程内的明细采样（功率、电压、电流、相数、能量）
- `states`：online / asleep / offline 状态时段
- `updates`：软件版本升级记录
- `geofences`：名称、中心点、半径、计价方式、电价、服务费
- `addresses`：逆地理编码结果与命名地点
- `tokens` / 加密凭据
- `import_*`：TeslaFi / apiscraper / CSV 导入任务与断点

## 3. NIO Mate 技术方案建议

### 3.1 不重写为 Elixir，保持 Node + TS + React/Electron

理由：
- 现有 100+ 测试、NIO 登录、会话续期、抓包配置、告警、福利/订单、Electron 托盘都已在此栈中。
- TeslaMate 的价值在于**领域模型、记录口径、仪表盘和集成能力**，不是 Elixir 语法本身。
- 重写会丢失已有 NIO 协议细节，收益低。

对齐方式：
- 服务端（`scripts/`）承担 TeslaMate 的 Log + Settings 域；
- 前端（React）承担 LiveView + 仪表盘展示；
- 可选地在 Docker Compose 里同时提供 Grafana 与 Mosquitto，直接复用 TeslaMate 生态的 dashboard 与 MQTT 消费习惯；
- 数据库默认仍用 SQLite（NAS 友好），Docker 版提供可选 PostgreSQL 驱动/同步出口，兼容 Grafana Postgres 数据源。

### 3.2 Docker 拓扑（目标）

```yaml
services:
  nio-mate:        # 采集 + 规则 + Web/API（现有 fetcher/app 合并或分进程）
  database:        # 可选 Postgres，用于 Grafana 直连与大数据量
  grafana:         # 预置 NIO Mate dashboard 数据源指向 database
  mosquitto:       # 可选 MQTT Broker，发布车辆状态
```

默认单机轻量模式可不启动 database/grafana/mosquitto，功能仍可用；启用对齐模式时打开。

### 3.3 采集与精度约束

TeslaMate 依赖 1Hz streaming；NIO API 是签名 URL + 轮询（当前最短 15 分钟），因此：
- 行驶/充电期间增加「高频轮询」档位（建议 60–300 秒，可配置，带 sign 过期风险提示）；
- 不伪造 1Hz 曲线；所有图表标注采样区间；
- 行程边界使用 `vehicle_state` / 位移 / 时间阈值切分，充电过程使用 `charge_state` 翻转切分；
- 在数据层保留原始 `positions`，聚合层允许重算。

## 4. 功能对齐清单

| TeslaMate 功能 | NIO Mate 现状 | 对齐方案 | 优先级 |
|---|---|---|---|
| 驱动/行程记录（Drives） | 有每日路径、行程接口 | 新增 `drives` 表与自动切分、详情页、GPX 导出 | P0 |
| 充电过程与明细（Charging Processes / Charges） | 有家充月统计、换电订单 | 自动切段 + 家充/换电统一为充电会话，记录功率曲线 | P0 |
| 充电费用与电价 | 无 | `geofences` 计价（按度/按分钟/服务费）+ 手动覆盖 | P0 |
| 电池健康（Battery Health） | 仅满电续航标签 | 容量估算、衰减曲线、LFP/可用容量设置 | P0 |
| 续航口径（理想/额定/预估） | 部分 | 全局设置 + 每车口径 | P0 |
| 状态时间线（States：online/asleep/offline） | 有车况状态 | `states` 时段表 + Timeline 图 | P0 |
| 停放耗电（Vampire Drain） | 无 | 基于 states/position SOC 计算 | P0 |
| 能耗/效率（Efficiency） | 日增里程与趋势 | kWh/100km、净/总能耗、月度统计 | P0 |
| 统计（Statistics） | 部分 | 按周/月/年聚合报表 | P0 |
| 地址与地点（Addresses） | 逆地理编码已有 | `addresses` 缓存 + 地点聚合 | P1 |
| 地理围栏（Geofences） | 无 | 增删改查 + 进入/离开事件 + 计价 | P1 |
| 里程图表（Mileage） | 有总里程趋势 | 对齐多车与 lifetime 视图 | P1 |
| 软件更新记录（Updates） | 有版本字段 | 版本变化事件 + 升级时间线 | P1 |
| 温度（Temperatures） | 有内/外温度采样 | 温度历史图 | P1 |
| 已访问地图（Visited） | 每日路径地图 | 全国/城市/地点 lifetime 地图 | P1 |
| Trip / Timeline 页面 | 有路径与时段 | 统一 trip 详情与时间线 | P1 |
| 多车/多账号 | 部分（profile + vehicle_id） | 账户—车辆两级模型与聚合视图 | P1 |
| 导入（TeslaFi/apiscraper/CSV） | 无 | 通用 CSV/JSON 导入 + 断点/拒绝报告 | P1 |
| MQTT 发布 | 无 | 对齐 `nio_mate/cars/$car_id/*` 主题与 HA discovery | P1 |
| Grafana 仪表盘 | 无 | 提供预置 dashboard JSON（基于对齐后的数据） | P1 |
| PWA | 无 | manifest + service worker，移动端可安装 | P2 |
| 多语言与主题 | 中文、深浅色 | 多语言 + light/dark/system 设置 | P2 |
| 登录与 API | NIO 登录 + 本机接口 | 访问密码已有，补 API 鉴权与只读 token | P1 |
| 日志休眠/暂停（suspend/resume） | 轮询策略 | 每车可暂停/恢复拉取，降低误唤醒 | P1 |
| e-mail/Telegram 通知 | Webhook 已有（飞书/企微/钉钉） | 扩展模板与事件类型 | P2 |

## 5. 分阶段实施

### 阶段 1：数据底座与驱动记录
- 扩展 `scripts/analytics-store.ts`：新增 `positions`、`drives`、`states`、`updates`、`car_settings`、`global_settings`、`geofences`、`addresses`、`charging_processes`、`charges`
- 统一以 `(profile, vehicle_id, ...)` 作用域隔离多账号多车
- 迁移与保留策略：原始 positions 按天聚合后清理，汇总永久保留
- 计算服务：行程切分、状态时段、升级事件
- 前端：行程列表/详情、状态时间线、效率与统计图

### 阶段 2：充电与费用
- 充电会话自动切段与明细
- 家充 HAR 数据、换电订单并入充电会话
- 地理围栏、电价、服务费、按车费用设置
- 充电统计 dashboard

### 阶段 3：生态与部署
- MQTT 发布与 Home Assistant discovery
- Grafana 预置 dashboard 与 Compose 可选服务
- PWA、多语言、主题
- CSV/JSON 导入导出、GPX、API 鉴权

## 6. 明确不做/延后

- 不实现 Tesla 的 streaming 式 1Hz 原始曲线（受 NIO API 限制）。
- 不重写为 Elixir/Phoenix；只对齐数据模型与行为。
- 不复制 TeslaMate 品牌与标识；不复用其 NOTICE 中的名义。
- 不默认打开 Postgres/Grafana/Mosquitto，保持 NAS 轻量部署可用。

## 7. 验收口径

- 同一辆 NIO 车在 NIO Mate 中能查到与 TeslaMate 模型对应的 Drives / Charging Processes / States / Updates / Geofences / Addresses 记录。
- 关键页面与 TeslaMate dashboard 能力对应（至少 battery health、drives、charges、efficiency、timeline、trip、vampire drain、states、updates、statistics、visited、temperatures）。
- MQTT 主题可被 Home Assistant/Node-RED 消费。
- 许可证：仓库根目录存在 AGPL-3.0-or-later LICENSE 与 NOTICE，修改标注清晰。

## 8. 落地进度

2026-12-30 按 TeslaMate 4.6.0 的仪表盘逐页核对。第 2–5 节是最初的方案，保留作记录，以本节为准。

| TeslaMate | NIO Mate |
|---|---|
| Drives、Drive Details | 行程记录、行程地图：路线、速度和电量曲线、速度分布、爬升、能量回收、同一路线对比、导出 GPX 和 CSV |
| Charges、Charge Details | 充换电记录：功率、电量、电压和电流曲线，两次充电对比，分时电价。以前的充电从行程推算，地点取自路线，花费按围栏电价估算 |
| Battery Health | 电池与续航：现在这块电池每月的满电度数和里程；没有度数时看满电标准续航 |
| Projected Range | 电池与续航：真实续航，按气温分档 |
| Vampire Drain | 电池与续航：每月停车掉电；单次停车在记录时间线，单个地点在地点与足迹 |
| Efficiency | 电池与续航的车速和电耗，历史趋势的行驶电耗和综合电耗 |
| Drive Stats | 统计总览的驾驶概况，行程详情的速度分布，地点与足迹 |
| Charging Stats | 充电习惯、补能地点、成本回顾。没有快充曲线汇总和充电热力图 |
| Statistics、Mileage、Charge Level、Temperatures | 统计总览、历史趋势 |
| States、Timeline、Updates | 记录时间线（包括以前的行程和停车）、软件更新 |
| Visited、Locations、Trip | 地点与足迹、旅途 |
| Geo-Fences、Cost | 地理围栏：分时电价、停车费、到达和离开提醒 |
| MQTT、Home Assistant | 见 ADR 0017、0022 |

- 推迟：快充曲线汇总和充电热力图，等记录到足够的快充再做。
- 蔚来不提供：逐秒的车速和功率、以前的气温（改用当地的历史天气，见 [ADR 0032](adr/0032-earlier-weather.md)）、以前充电的准确时间和实际花费。
- 不做：Grafana、PostgreSQL、TeslaFi 导入。部署变重，也不带来新数据。

读数怎样变成结论：

- **容量按每块电池分开算**，换电后重新开始，不把几块电池连成一条衰减曲线。用当月中位数，车辆的估算会随电量上下浮动一两度。
- **停车掉电用电量百分比，不用度数**：停车后电池会回升，剩余度数在几小时内会变多，短时间停车算出来是负的。只算 6 小时以上的停车，再短就小于读数本身的误差。
