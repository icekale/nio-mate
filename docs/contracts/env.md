# 环境变量与配置契约

> 状态：冻结（Phase 1 前置）
> 源码基线：分支 `main`，提交 `64537d9`（`64537d9cb6c032a2a87d402ca784aaa24c8e8f52`）
> 机器可读版本：同目录 `env.schema.json`（`version 1`）；覆盖检查：`scripts/env-contract.test.ts`
> 范围：`scripts/`、`electron/`、`src/`、`apps/`、`deploy/` 中全部 `NIO_*` 环境变量读取、动态前缀、兼容别名、配置 API 遮罩与轮询默认值。非环境常量（如 `src/lib/power.ts` 的 `NIO_SITE_CERT` / `NIO_SITE_CERT_NOT_AFTER`）不在本契约内。

## 0. 约定

- **读取入口**：应用代码从 `process.env` 读取（个别纯函数接收 env 对象：`poll-interval.ts`、`vehicle-alerts.ts`、`tray-panel.ts`；Electron 托盘用 `parseEnvFromFile` 直接解析 `config.env`，不写 `process.env`）。配置文件解析/回写由 `scripts/env-file.ts` 自实现，加载由 `dotenv` 负责。
- **分组**：`vehicle` / `change` / `general` / `map` 对应 `scripts/env-file.ts` 的四段键数组，也是 `/api/config` 返回的段；`runtime`（运行/部署）与 `side-features`（侧功能扩展）不进入 `/api/config`。`WEB_PORT` 不是 `NIO_` 前缀，但属于 `general` 配置段，故一并登记。
- **默认值**：`env.schema.json` 的 `default` 优先取 `deploy/.env.example` 的值；模板未列出的键取代码里的有效回退；两者都没有时为 `null`。模板值不总等于运行语义（例如 `NIO_CHECKIN_AUTO` 模板为 `1`，旧配置缺省时按只查询处理）。
- **布尔约定**：仅字符串 `"1"` 开启；`"0"`、空值、未设置及其他值一律视为关闭。唯一例外是 `NIO_DISABLE_GPU`：仅 `"0"` 允许 GPU，缺省与其他值都禁用硬件加速。
- **数值约定**：轮询间隔用 `parsePollSec`：`Number(value)`，非有限或 `<= 0` 回退默认，否则 `Math.max(15, Math.floor(n))`；库存监控间隔用 `parseInt` 后 `Math.max(60, n)`，非数值回退 300。
- **空串与回退**：读取点用 `??`、`||` 或 truthy 判断，结果不同；别名表与各变量说明已逐项标明。
- **敏感标记**：`sensitive=true` 表示值可能是凭据或匹配遮罩后缀规则；`maskedByConfigApi=true` 表示该键位于 `/api/config` 四段之一且键名匹配遮罩规则（详见 §4）。

## 1. 变量清单

完整结构化清单见 `env.schema.json` 的 `variables`（当前 111 个主变量；别名 21 个单列于 §3）。

### 1.1 vehicle（车辆与车况）

#### 1.1.1 配置段 vehicle（`VEHICLE_ENV_KEYS`，31 键）

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_VEHICLE_API_URL` | 是（/api/config 遮罩） | `""`（空） | 别名 NIO_API_URL；手动模式完整请求 URL（含 sign / timestamp）；留空时走蔚来账号会话或 widget 模式。 | scripts/env-file.ts<br>scripts/nio-api.ts<br>scripts/fetch-vehicle.ts<br>scripts/quick-auth.ts<br>src/lib/api-status.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_VEHICLE_ACCESS_TOKEN` | 是（/api/config 遮罩） | `""`（空） | 别名 NIO_ACCESS_TOKEN、NIO_VEHICLE_AUTHORIZATION、NIO_AUTHORIZATION；Authorization Bearer Token；签到与换电在各自 Token 缺省时回退到此值。 | scripts/env-file.ts<br>scripts/nio-api.ts<br>scripts/nio-widget.ts<br>scripts/nio-checkin.ts<br>scripts/nio-change.ts<br>scripts/fetch-vehicle.ts<br>scripts/quick-auth.ts<br>src/lib/api-status.ts<br>electron/main.ts |
| `NIO_VEHICLE_USER_AGENT` | 否 | — | 别名 NIO_USER_AGENT；缺省时 nio-api / widget / 签到各用内置 UA；组件模式与 RVS 模式内置 UA 不同。 | scripts/env-file.ts<br>scripts/nio-api.ts<br>scripts/nio-widget.ts<br>scripts/nio-checkin.ts |
| `NIO_VEHICLE_API_METHOD` | 否 | `GET` | 别名 NIO_API_METHOD；统一转大写；非 GET/HEAD 且提供 body 时自动补 Content-Type: application/json。 | scripts/env-file.ts<br>scripts/nio-api.ts |
| `NIO_VEHICLE_POLL_DRIVING_SEC` | 否 | `900` | 最小值 15；vehicle_state === 1（行驶中）时使用。 | scripts/env-file.ts<br>scripts/poll-interval.ts<br>src/lib/poll-schedule.ts<br>deploy/.env.example<br>electron/main.ts<br>scripts/postman-to-env.ts |
| `NIO_VEHICLE_POLL_DAY_SEC` | 否 | `1800` | 最小值 15；非行驶且本地时间 09:00–17:00（含 17:00 整分）使用。 | scripts/env-file.ts<br>scripts/poll-interval.ts<br>src/lib/poll-schedule.ts<br>deploy/.env.example<br>electron/main.ts<br>scripts/postman-to-env.ts |
| `NIO_VEHICLE_POLL_NIGHT_SEC` | 否 | `3600` | 最小值 15；非行驶且夜间 17:01–08:59 使用。 | scripts/env-file.ts<br>scripts/poll-interval.ts<br>src/lib/poll-schedule.ts<br>deploy/.env.example<br>electron/main.ts<br>scripts/postman-to-env.ts |
| `NIO_CHECKIN_AUTO` | 否 | `1` | 布尔：仅 "1" 开启；模板默认 1；仅 "1" 提交每日签到，缺省/旧配置按只查询状态处理。 | scripts/env-file.ts<br>scripts/fetch-checkin.ts<br>scripts/checkin-schedule.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_CHECKIN_RANDOM` | 否 | `0` | 布尔：仅 "1" 开启；在 09:00–22:00 内按日期稳定取随机时刻。 | scripts/env-file.ts<br>scripts/checkin-schedule.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_RADIO_CHECKIN_AUTO` | 否 | `0` | 布尔：仅 "1" 开启；NIO Radio 每日收听签到与日历奖励领取。 | scripts/env-file.ts<br>scripts/fetch-checkin.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_WELFARE_AUTO_COMPENSATE` | 否 | `0` | 布尔：仅 "1" 开启；仅在官方标记可补签时自动补签（消耗补签卡）。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_WELFARE_AUTO_CLAIM` | 否 | `0` | 布尔：仅 "1" 开启；自动领取明确可领取的福利奖励。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_WELFARE_AUTO_CLAIM_CENTER` | 否 | `0` | 布尔：仅 "1" 开启；自动领取任务中心与已加入社群中已达成未领取的奖励。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_WELFARE_AUTO_BROWSE` | 否 | `0` | 布尔：仅 "1" 开启；自动完成浏览类任务（停留与滚动按官方规则等待后上报）。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_GROUP_BOX_AUTO_RECEIVE` | 否 | `0` | 布尔：仅 "1" 开启；自动领取群聊盲盒，链接来自 NIO_GROUP_BOX_LINKS。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_GROUP_BOX_LINKS` | 否 | `""`（空） | 逗号或空白分隔；支持群盲盒链接或 group_id:instance_id[:plan_id]。不匹配遮罩后缀，但内容含群/盲盒标识。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example |
| `NIO_LANDING_BOX_AUTO_OPEN` | 否 | `0` | 布尔：仅 "1" 开启；自动打开活动落地页盲盒。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_ACTIVITY_AUTO_CHECKIN` | 否 | `0` | 布尔：仅 "1" 开启；仅对已报名活动自动签到，不做活动报名。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_ACTIVITY_IDS` | 否 | `""`（空） | 活动集合 id，逗号或空白分隔；留空时从活动列表自动发现线上活动（前 3 页）。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example |
| `NIO_MYSTERY_BOX_AUTO_OPEN` | 否 | `0` | 布尔：仅 "1" 开启；自动打开福利奖励里的盲盒。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_MYSTERY_BOX_CHANNEL` | 否 | `Android` | 值为 iOS（忽略大小写）时用 iOS；其他值或未设置均为 Android。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example<br>src/lib/env-config.ts |
| `NIO_MYSTERY_BOX_BLACKBOX` | 是（/api/config 遮罩） | `""`（空） | 手工固定同盾 Black-Box（会过期，仅排查/无浏览器环境用），优先级高于现场生成。 | scripts/env-file.ts<br>scripts/mystery-box-blackbox.ts<br>deploy/.env.example<br>electron/main.ts |
| `NIO_MYSTERY_BOX_APPVER` | 否 | — | 可选，开盒请求额外附带 App 版本；H5 流程默认不带。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example |
| `NIO_MYSTERY_BOX_DEVICE_ID` | 否 | — | 可选，开盒请求额外附带设备号；H5 流程默认不带。 | scripts/env-file.ts<br>scripts/fetch-welfare.ts<br>deploy/.env.example |
| `NIO_NOTIFY_WEBHOOK` | 是（/api/config 遮罩） | `""`（空） | 签到、告警、福利结果推送地址；飞书/企业微信/钉钉自动匹配消息体，否则发通用 JSON。 | scripts/env-file.ts<br>scripts/notify.ts<br>deploy/.env.example |
| `NIO_CHECKIN_API_URL` | 是（/api/config 遮罩） | `""`（空） | 签到状态查询 GET 地址；留空或包含 /award_cn/checkin 时用内置 DEFAULT_CHECKIN_URL。 | scripts/env-file.ts<br>scripts/nio-checkin.ts<br>scripts/quick-auth.ts<br>src/lib/auth-slots.ts<br>src/lib/api-status.ts<br>deploy/.env.example |
| `NIO_CHECKIN_ACCESS_TOKEN` | 是（/api/config 遮罩） | `""`（空） | 签到 Token；缺省时依次回退 NIO_VEHICLE_ACCESS_TOKEN、NIO_ACCESS_TOKEN。 | scripts/env-file.ts<br>scripts/nio-checkin.ts<br>scripts/quick-auth.ts<br>src/lib/api-status.ts<br>deploy/.env.example |
| `NIO_VEHICLE_STATUS_URL` | 是（/api/config 遮罩） | `""`（空） | 车况整包补充接口 URL；仅在已登录且 URL 属于当前车辆时合并。 | scripts/env-file.ts<br>scripts/vehicle-extra.ts<br>scripts/quick-auth.ts<br>src/lib/auth-slots.ts |
| `NIO_JOURNEY_API_URL` | 是（/api/config 遮罩） | `""`（空） | 最近行程补充接口 URL。 | scripts/env-file.ts<br>scripts/vehicle-extra.ts<br>scripts/quick-auth.ts<br>src/lib/auth-slots.ts |
| `NIO_DAILY_API_URL` | 是（/api/config 遮罩） | `""`（空） | 当日里程补充接口 URL。 | scripts/env-file.ts<br>scripts/vehicle-extra.ts<br>scripts/quick-auth.ts<br>src/lib/auth-slots.ts |
| `NIO_VEHICLE_EXTRA_TOKEN` | 是（/api/config 遮罩） | `""`（空） | 补充接口 Bearer Token；未配置时沿用车辆 Token。 | scripts/env-file.ts<br>scripts/vehicle-extra.ts<br>scripts/quick-auth.ts |

#### 1.1.2 车辆接口直读变量与 `NIO_VEHICLE_` 动态参数（不经 `/api/config`）

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_VEHICLE_API_MODE` | 否 | — | 别名 NIO_API_MODE；toLowerCase 后为 widget 时走小组件 URL；另可由 NIO_VEHICLE_ID + NIO_VEHICLE_DEVICE_ID 同时存在触发 widget 模式。 | scripts/nio-api.ts<br>scripts/fetch-vehicle.ts<br>src/lib/api-status.ts |
| `NIO_VEHICLE_API_BODY` | 是 | — | 别名 NIO_API_BODY；仅非 GET/HEAD 请求发送；先 trim，空串视为未设置。 | scripts/nio-api.ts |
| `NIO_VEHICLE_API_HEADERS` | 是 | — | 别名 NIO_API_HEADERS；JSON 对象合并到请求头；非法 JSON 时 nio-api 抛「不是合法 JSON」，nio-widget 直接 JSON.parse。 | scripts/nio-api.ts<br>scripts/nio-widget.ts<br>scripts/fetch-vehicle.ts |
| `NIO_VEHICLE_API_SIGN` | 是 | — | 别名 NIO_API_SIGN；固定 sign；需与 NIO_VEHICLE_API_TIMESTAMP 同时存在才走固定签名分支，否则需要 NIO_VEHICLE_SIGN_SECRET。 | scripts/nio-widget.ts |
| `NIO_VEHICLE_API_TIMESTAMP` | 否 | — | 别名 NIO_API_TIMESTAMP；固定 timestamp；与 NIO_VEHICLE_API_SIGN 成对使用。 | scripts/nio-widget.ts |
| `NIO_VEHICLE_SIGN_SECRET` | 是 | — | 别名 NIO_SIGN_SECRET；自动签名密钥，按 NIO_VEHICLE_SIGN_ALGO 计算 sign。 | scripts/nio-widget.ts |
| `NIO_VEHICLE_SIGN_ALGO` | 否 | `md5_append` | 别名 NIO_SIGN_ALGO；md5_append（默认）\| md5_prepend \| md5_append_key；其他值回退 md5_append。 | scripts/nio-widget.ts |
| `NIO_VEHICLE_AUTHORIZATION` | 是 | — | 别名 NIO_AUTHORIZATION；widget 请求头 token 回退链末端，低于 ACCESS_TOKEN 与 NIO_ACCESS_TOKEN。 | scripts/nio-widget.ts |
| `NIO_VEHICLE_COOKIE` | 是 | — | 别名 NIO_COOKIE；widget 请求头整段 Cookie。 | scripts/nio-widget.ts |
| `NIO_VEHICLE_ID` | 否 | — | 经动态前缀读取；别名 NIO_ID；widget 参数必填（缺失抛 NIO_VEHICLE_ID 未设置）；与 DEVICE_ID 同时存在可触发 widget 模式。 | scripts/nio-widget.ts<br>scripts/nio-api.ts<br>scripts/fetch-vehicle.ts |
| `NIO_VEHICLE_DEVICE_ID` | 否 | — | 经动态前缀读取；别名 NIO_DEVICE_ID；widget 参数必填（Postman Params 里的 device_id）。 | scripts/nio-widget.ts<br>scripts/nio-api.ts<br>scripts/fetch-vehicle.ts |
| `NIO_VEHICLE_REGION` | 否 | `cn` | 经动态前缀读取；别名 NIO_REGION | scripts/nio-widget.ts |
| `NIO_VEHICLE_APP_ID` | 否 | `10002` | 经动态前缀读取；别名 NIO_APP_ID | scripts/nio-widget.ts |
| `NIO_VEHICLE_LANG` | 否 | `zh-CN` | 经动态前缀读取；别名 NIO_LANG | scripts/nio-widget.ts |
| `NIO_VEHICLE_APP_VER` | 否 | `6.5.3` | 经动态前缀读取；别名 NIO_APP_VER | scripts/nio-widget.ts |
| `NIO_VEHICLE_WIDGET_FUNCTIONS` | 否 | `rvs_run_frequent_appointment,rvs_set_defender_mode,rvs_rpa_out,rvs_exe_findme` | 经动态前缀读取；别名 NIO_WIDGET_FUNCTIONS | scripts/nio-widget.ts |
| `NIO_VEHICLE_WIDGET_SIZE` | 否 | `medium` | 经动态前缀读取；别名 NIO_WIDGET_SIZE；手工 widget 模式默认 medium；账号会话的 widgetUrl 固定 large，不读此变量。 | scripts/nio-widget.ts |

### 1.2 change（换电与服务订单）

#### 1.2.1 配置段 change（`CHANGE_ENV_KEYS`，8 键）

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_CHANGE_API_URL` | 是（/api/config 遮罩） | `""`（空） | 换电/服务订单完整请求 URL；空值与 NIO_CHANGE_API_MODE 决定 cursor/raw/params 模式。 | scripts/env-file.ts<br>scripts/nio-change.ts<br>scripts/fetch-change.ts<br>scripts/quick-auth.ts<br>src/lib/api-status.ts<br>deploy/.env.example |
| `NIO_CHANGE_ACCESS_TOKEN` | 是（/api/config 遮罩） | `""`（空） | 换电 Token；请求时按 NIO_CHANGE_ACCESS_TOKEN → NIO_ACCESS_TOKEN → NIO_VEHICLE_ACCESS_TOKEN 去重依次尝试。 | scripts/env-file.ts<br>scripts/nio-change.ts<br>scripts/fetch-change.ts<br>scripts/quick-auth.ts<br>src/lib/api-status.ts<br>deploy/.env.example |
| `NIO_CHANGE_USER_AGENT` | 否 | `NextevCar/6.3.0 (com.do1.WeiLaiApp; build:2586; iOS 26.2.1)` | 经动态前缀读取；缺省用内置 NextevCar UA；空字符串时因 \|\| 也回退内置 UA。 | scripts/env-file.ts<br>scripts/nio-change.ts<br>src/lib/env-config.ts<br>deploy/.env.example |
| `NIO_CHANGE_MOBILEINFO` | 是（/api/config 遮罩） | — | 经动态前缀读取；仅在显式非空时发送 mobileinfo 请求头。 | scripts/env-file.ts<br>scripts/nio-change.ts |
| `NIO_CHANGE_API_METHOD` | 否 | `POST` | 统一转大写；GET/HEAD 不带 body，其余缺省 body 为 {}。 | scripts/env-file.ts<br>scripts/fetch-change.ts |
| `NIO_CHANGE_API_BODY` | 是（/api/config 遮罩） | `{}` | 先 trim；空串回退 {}（每次请求发送请求体前转换）。 | scripts/env-file.ts<br>scripts/fetch-change.ts |
| `NIO_CHANGE_API_MODE` | 否 | — | 缺省或 cursor 走 App 游标翻页；raw 关闭游标且不回填；params 走旧参数分页/回填。 | scripts/env-file.ts<br>scripts/nio-change.ts<br>scripts/fetch-change.ts<br>scripts/quick-auth.ts<br>src/lib/api-status.ts |
| `NIO_CHANGE_POLL_INTERVAL` | 否 | `86400` | 最小值 15；非空时作为换电拉取间隔；空/缺省回退 NIO_POLL_INTERVAL。 | scripts/env-file.ts<br>scripts/poll-interval.ts<br>deploy/.env.example<br>electron/main.ts<br>scripts/postman-to-env.ts |

#### 1.2.2 换电直读变量、`NIO_CHANGE_` 动态参数与头部覆盖

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_CHANGE_API_BASE` | 否 | `https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder` | 模块加载时读取一次；buildChangeUrlWithPaging 的基址，运行中修改需重启进程。 | scripts/nio-change.ts |
| `NIO_CHANGE_API_HEADERS` | 是 | — | JSON 对象合并到换电请求头；JSON.parse 无 try/catch，非法 JSON 直接抛错。 | scripts/nio-change.ts |
| `NIO_CHANGE_COOKIE` | 是 | — | 经动态前缀读取；经 readChangeEnv("COOKIE") 读取；Electron 首次启动会把模板占位 tgw_l7_route=你的cookie 清空。 | scripts/nio-change.ts<br>electron/main.ts |
| `NIO_CHANGE_HASH_TYPE` | 否 | `sha256` | 经动态前缀读取；非空时 buildChangeUrl 走 params 模式，usesLedgerBackfill 也视为显式配置。 | scripts/nio-change.ts<br>scripts/fetch-change.ts<br>src/lib/api-status.ts |
| `NIO_CHANGE_LANG` | 否 | `zh` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_REGION` | 否 | `US` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_TZ_OFFSET` | 否 | `28800` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_NIO_APP_VERSION` | 否 | `6.5.3` | 经动态前缀读取；代码里参数名为 nioAppVersion；前缀拼接后变量名即 NIO_CHANGE_NIO_APP_VERSION。 | scripts/nio-change.ts |
| `NIO_CHANGE_APP_VERSION` | 否 | `5.31.0` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_ORDER_CONF_VERSION` | 否 | `5.31.0` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_APP_VER` | 否 | `6.5.3` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_OFFSET` | 否 | `0` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_LIMIT` | 否 | `200` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_ORDER_TYPES` | 否 | `pe_shaman,pe_shaman_change,service_pe_discharge,battery_flexible_upgrade,nsom_so_maintenance,nsom_so_chauffeur,chauffeur_vehicle_delivery,so_case_accident` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_IN_PROGRESS_STATUS` | 否 | `false` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_PAGINATION_METHOD` | 否 | `2` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_ACCEPT` | 否 | `application/json, text/plain, */*` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_ACCEPT_ENCODING` | 否 | `gzip, deflate, br, zstd` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_ACCEPT_LANGUAGE` | 否 | `zh-CN,zh-Hans;q=0.9` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_CONTENT_TYPE` | 否 | `application/json` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_CONNECTION` | 否 | `keep-alive` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_ORIGIN` | 否 | `null` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_PRIORITY` | 否 | `u=3, i` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_SEC_FETCH_DEST` | 否 | `empty` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_SEC_FETCH_MODE` | 否 | `cors` | 经动态前缀读取 | scripts/nio-change.ts |
| `NIO_CHANGE_SEC_FETCH_SITE` | 否 | `cross-site` | 经动态前缀读取 | scripts/nio-change.ts |

### 1.3 general（通用与托盘）

`GENERAL_ENV_KEYS` 共 3 键；`TRAY_ENV_KEYS` 仅包含 `NIO_TRAY_DISPLAY`，作为 `PUT /api/config/tray` 的写入口，GET 时该键在 `general` 段返回。

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_POLL_INTERVAL` | 否 | `3600` | 最小值 15；兼容回退：仅在 NIO_CHANGE_POLL_INTERVAL 为空时作为换电间隔；缺省或非法时 getChangePollIntervalSec 回退 86400。 | scripts/env-file.ts<br>scripts/poll-interval.ts<br>deploy/.env.example<br>deploy/docker-compose.yml<br>deploy/Dockerfile.fetcher<br>scripts/postman-to-env.ts<br>src/App.tsx |
| `NIO_TRAY_DISPLAY` | 否 | `soc,range` | 逗号分隔；合法项 soc, range, actual_range, vehicle_state, mileage, orders；未知项丢弃，全部无效回退默认。general（GET）与 tray（PUT /api/config/tray）共用此键。 | scripts/env-file.ts<br>electron/status.ts<br>src/lib/tray-display.ts<br>deploy/.env.example<br>electron/main.ts<br>src/lib/env-config.ts |
| `WEB_PORT` | 否 | `8088` | 非 NIO_ 前缀但属于 general 配置段的唯一键；应用进程不读取，仅 docker-compose 端口映射（${WEB_PORT:-8088}:80）与部署脚本使用。 | scripts/env-file.ts<br>deploy/.env.example<br>deploy/docker-compose.yml<br>deploy/setup.sh<br>deploy/qnap-setup.sh |

### 1.4 map（地图）

`MAP_ENV_KEYS` 共 3 键。

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_AMAP_WEB_SERVICE_KEY` | 是（/api/config 遮罩） | `""`（空） | 高德 Web 服务 Key，用于 /api/geocode/reverse 逆地理编码。 | scripts/env-file.ts<br>scripts/amap-geocode.ts<br>scripts/app-server.ts<br>deploy/.env.example |
| `NIO_AMAP_JS_KEY` | 是（/api/config 遮罩） | `""`（空） | 高德 Web 端 JS Key；配置后每日行驶路径切换高德底图，否则用 OpenStreetMap。 | scripts/env-file.ts<br>scripts/amap-geocode.ts<br>src/lib/map-tiles.ts<br>deploy/.env.example<br>src/lib/env-config.ts |
| `NIO_AMAP_JS_SECURITY_CODE` | 是（/api/config 遮罩） | `""`（空） | JS API 安全密钥 jscode；当前源码仅登记在 MAP_ENV_KEYS 与配置表单，无读取消费点；因 _CODE 后缀被遮罩。 | scripts/env-file.ts<br>deploy/.env.example<br>src/lib/env-config.ts |

### 1.5 runtime（运行与部署，不进入 `/api/config`）

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_ENV_FILE` | 否 | — | 配置文件路径覆盖；getEnvFilePath 返回 NIO_ENV_FILE ?? path.join(path.resolve(process.cwd()), "deploy", ".env")。Docker 设为 /app/deploy/.env，Electron 设为 userData/config.env。 | scripts/env-file.ts<br>scripts/stock-watch.ts<br>scripts/app-server.ts<br>electron/main.ts<br>deploy/docker-compose.yml |
| `NIO_DATA_DIR` | 否 | — | 数据根目录；缺省 path.join(NIO_PROJECT_ROOT ?? cwd, "data")；有登录会话时子目录切到 <父目录>/profiles/<profile>/<vehicleId\|account>。 | scripts/paths.ts<br>scripts/analytics-store.ts<br>scripts/app-server.ts<br>electron/main.ts<br>deploy/docker-compose.yml<br>deploy/Dockerfile.fetcher |
| `NIO_NODE_BIN` | 否 | — | 可选：打包 `.app` 时复制进 Resources/bin/node 的 Node 运行时路径。 | scripts/bundle-tauri-app.mjs |
| `NIO_SIDECAR_ENV_FILE` | 否 | — | 桌面包路径覆盖：sidecar 使用的 config.env 路径。 | apps/session/sidecar.ts |
| `NIO_WEB_DIR` | 否 | `/app/web` | 静态资源目录；Docker 为 /app/web，桌面端指向打包后的 web 资源。 | apps/session/sidecar.ts<br>deploy/docker-compose.yml |
| `NIO_KEYS_DIR` | 否 | `/keys` | Docker 会话密钥目录，读取 session.key 解密 /data/session.enc。 | apps/session/sidecar.ts |
| `NIO_SIDECAR_PORT` | 否 | `17862` | Docker 内置 Node sidecar 的监听端口，仅绑定 127.0.0.1；Rust 通过 NIO_SIDECAR_HTTP_URL 代理请求。 | apps/session/sidecar.ts |
| `NIO_PROJECT_ROOT` | 否 | — | 项目根；缺省 process.cwd()；Electron 设为 app.getAppPath()。 | scripts/paths.ts<br>scripts/analytics-store.ts<br>electron/main.ts |
| `NIO_USER_DATA` | 否 | — | 用户数据目录；Electron 设为 app.getPath("userData")；缺省 path.dirname(dataDir)。 | scripts/storage-files.ts<br>electron/main.ts |
| `NIO_APP_MODE` | 否 | — | electron \| docker \| 未设置；由运行壳写入，不进入 /api/config。分支语义见文档 §7。 | electron/main.ts<br>apps/session/server.ts<br>scripts/sync-public-data.ts<br>scripts/quick-auth.ts<br>scripts/stock-watch.ts<br>scripts/app-server.ts |
| `NIO_FETCH_PORT` | 否 | `8787` | fetch-all --serve 的监听端口；Number(...) 转换，无范围校验。 | scripts/fetch-all.ts |
| `NIO_FETCH_HOST` | 否 | `127.0.0.1` | fetch-all --serve 的绑定地址；Docker legacy 跨容器访问需设 0.0.0.0。 | scripts/fetch-all.ts |
| `NIO_WEB_PASSWORD` | 是 | `""`（空） | trim 后非空即启用访问密码（登录页 + HMAC 签名 Cookie）；为空时仅允许 Host 127.0.0.1:17861 / localhost:17861。deploy/unraid/compose.yaml 用 ${NIO_WEB_PASSWORD:?} 强制要求。 | apps/session/server.ts<br>apps/session/compose.yaml<br>deploy/.env.example<br>deploy/unraid/compose.yaml<br>deploy/unraid/nio-mate.xml |
| `NIO_DISABLE_GPU` | 否 | `1` | 布尔：仅 "0" 关闭（缺省开启）；例外约定：仅 "0" 允许 GPU（且不追加 --disable-gpu 等开关）；缺省与其他值都禁用硬件加速。 | electron/main.ts |
| `NIO_DEVTOOLS` | 否 | `0` | 布尔：仅 "1" 开启；仅 !app.isPackaged 且 "1" 时自动打开 DevTools。 | electron/main.ts |
| `NIO_SKIP_LEGACY_MIGRATION` | 否 | `0` | 布尔：仅 "1" 开启；仅 "1" 跳过从相邻 nio-dash-plus 用户目录复制旧数据。 | electron/main.ts |
| `NIO_DESKTOP_NOTIFY_FILE` | 否 | — | 仅桌面壳设置：sidecar 将库存/车况提醒追加到该 JSON 队列，由 Tauri 轮询发送系统通知；Docker 不设置。 | scripts/desktop-notify.ts |
| `NIO_DASH_PORT` | 否 | `17861` | 仅 deploy/unraid/compose.yaml 端口映射插值使用，应用代码不读取。 | deploy/unraid/compose.yaml |
| `NIO_DASH_SECCOMP` | 否 | `/mnt/user/appdata/nio-mate/chromium-seccomp.json` | 仅 deploy/unraid/compose.yaml seccomp 路径插值使用，应用代码不读取。 | deploy/unraid/compose.yaml |

### 1.6 side-features（侧功能扩展，不进入 `/api/config`）

| 变量 | 敏感 | 默认 | 约束 / 说明 | 来源 |
| --- | --- | --- | --- | --- |
| `NIO_ALERT_LOW_SOC` | 否 | `20` | 最小值 0；低电量提醒阈值（%）；0 关闭低电量提醒；负数或非数值回退 20。充电中（charge_state === 1）不提醒。 | scripts/vehicle-alerts.ts<br>deploy/.env.example |
| `NIO_ALERT_COOLDOWN_MIN` | 否 | `360` | 有限数字且 > 0（无整数下限，如 0.5 合法）；同一持续提醒的重复冷却（分钟）；<=0 或非数值回退 360。 | scripts/vehicle-alerts.ts<br>deploy/.env.example |
| `NIO_STOCK_WATCH_URL` | 是 | — | 仅覆盖「换电订单」监控商品链接；驾享订单始终用内置链接。 | scripts/stock-watch.ts<br>deploy/.env.example |
| `NIO_STOCK_WATCH_POLL_SEC` | 否 | `300` | 最小值 60；库存检查间隔；parseInt 后 max(60, n)，非数值回退 300；可通过 PUT /api/stock-watch/poll-sec 写回 env 文件。 | scripts/stock-watch.ts<br>scripts/stock-watch-api.ts<br>apps/session/workspace.ts<br>deploy/.env.example |
| `NIO_STOCK_WATCH_COOKIE` | 是 | `""`（空） | goodsDetail 请求整段 Cookie；组装请求时先移除已有 SZCRtoken= 再附加 Token。 | scripts/stock-watch.ts<br>apps/session/workspace.ts<br>deploy/.env.example |
| `NIO_STOCK_WATCH_TOKEN` | 是 | `""`（空） | 写入 Cookie 的 SZCRtoken 值，同时作为 token 请求头发送。 | scripts/stock-watch.ts<br>apps/session/workspace.ts<br>deploy/.env.example |
| `NIO_CHECKIN_USER_AGENT` | 否 | — | 签到请求 UA；缺省回退 NIO_VEHICLE_USER_AGENT（已注册但未自定义时用签到内置 UA），不回退 NIO_USER_AGENT。 | scripts/nio-checkin.ts |
| `NIO_CHECKIN_API_HEADERS` | 是 | — | JSON 对象合并到签到请求头；非法 JSON 抛「不是合法 JSON」。 | scripts/nio-checkin.ts |
| `NIO_MYSTERY_BOX_PAGE_URL` | 是 | `https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page` | 盲盒指纹页面覆盖；未设置时用 LOTTERY_PAGE（自动附加 is_nav_show=false 与 wv=lg）。 | scripts/mystery-box-blackbox.ts |
| `NIO_CHROMIUM_PATH` | 否 | — | Playwright 截图/指纹用 Chromium 路径；未设置时若 /usr/bin/chromium 存在则用它，否则用 Playwright chrome 通道。 | scripts/mystery-box-blackbox.ts<br>deploy/.env.example |

## 2. 动态前缀

代码库只有两个动态读取辅助函数，均位于 `scripts/`，没有其他 `readXxxEnv` 风格前缀。模板式 `process.env[...]` 读取的静态前缀由测试自动扫描，必须在上表登记。

| 前缀 | 回退前缀 | 辅助函数 | 解析表达式 | 回退语义 | 已知后缀（默认值） |
| --- | --- | --- | --- | --- | --- |
| `NIO_VEHICLE_` | `NIO_` | `readVehicleEnv`（scripts/nio-widget.ts） | process.env[`NIO_VEHICLE_${name}`] ?? process.env[`NIO_${name}`] | ??：仅 null/undefined 回退；空字符串不回退到 NIO_<suffix>。 | ID（无默认，别名 NIO_ID）、DEVICE_ID（无默认，别名 NIO_DEVICE_ID）、REGION（cn，别名 NIO_REGION）、APP_ID（10002，别名 NIO_APP_ID）、LANG（zh-CN，别名 NIO_LANG）、APP_VER（6.5.3，别名 NIO_APP_VER）、WIDGET_FUNCTIONS（rvs_run_frequent_appointment,rvs_set_defender_mode,rvs_rpa_out,rvs_exe_findme，别名 NIO_WIDGET_FUNCTIONS）、WIDGET_SIZE（medium，别名 NIO_WIDGET_SIZE） |
| `NIO_CHANGE_` | — | `readChangeEnv`（scripts/nio-change.ts） | process.env[`NIO_CHANGE_${name}`]?.trim() ?? fallback | ?.trim() ?? fallback：空字符串 trim 后为 ""，不回退 fallback。 | HASH_TYPE（sha256）、LANG（zh）、REGION（US）、TZ_OFFSET（28800）、NIO_APP_VERSION（6.5.3）、APP_VERSION（5.31.0）、ORDER_CONF_VERSION（5.31.0）、APP_VER（6.5.3）、OFFSET（0）、LIMIT（200）、ORDER_TYPES（pe_shaman,pe_shaman_change,service_pe_discharge,battery_flexible_upgrade,nsom_so_maintenance,nsom_so_chauffeur,chauffeur_vehicle_delivery,so_case_accident）、IN_PROGRESS_STATUS（false）、PAGINATION_METHOD（2）、ACCEPT（application/json, text/plain, */*）、ACCEPT_ENCODING（gzip, deflate, br, zstd）、ACCEPT_LANGUAGE（zh-CN,zh-Hans;q=0.9）、CONTENT_TYPE（application/json）、CONNECTION（keep-alive）、ORIGIN（null）、PRIORITY（u=3, i）、SEC_FETCH_DEST（empty）、SEC_FETCH_MODE（cors）、SEC_FETCH_SITE（cross-site）、USER_AGENT（NextevCar/6.3.0 (com.do1.WeiLaiApp; build:2586; iOS 26.2.1)）、MOBILEINFO（无默认）、COOKIE（无默认） |

- `NIO_VEHICLE_<NAME>` 回退 `NIO_<NAME>` 的“回退前缀”不能用于覆盖校验的兜底匹配：测试只把主前缀 `NIO_VEHICLE_` / `NIO_CHANGE_` 作为动态前缀覆盖；不带前缀的兼容键必须逐个登记在 `aliases`（见 §3）。
- 每个已知后缀的变量名与默认值都显式登记在 `variables`（`NIO_CHANGE_NIO_APP_VERSION` 是代码参数名 `NIO_APP_VERSION` 的直译结果，保持原样）。

## 3. 兼容别名（21 个）

以下旧键在主键缺失时回退；它们不进入 `/api/config` 四段，也不会被遮罩（除非显式写入配置文件段）。

| 别名 | 目标变量 | 解析规则 | 来源 | 说明 |
| --- | --- | --- | --- | --- |
| `NIO_API_URL` | `NIO_VEHICLE_API_URL` | process.env.NIO_VEHICLE_API_URL ?? process.env.NIO_API_URL（结果 trim；仅 null/undefined 回退，空字符串不回退） | scripts/nio-api.ts, scripts/fetch-vehicle.ts, src/lib/api-status.ts | fetch-vehicle 用 \|\| 判断是否已配置；api-status 的 str() 会跳过空值再取别名。 |
| `NIO_API_MODE` | `NIO_VEHICLE_API_MODE` | process.env.NIO_VEHICLE_API_MODE ?? process.env.NIO_API_MODE（toLowerCase） | scripts/nio-api.ts, scripts/fetch-vehicle.ts, src/lib/api-status.ts | 值为 widget 时启用小组件模式。 |
| `NIO_API_METHOD` | `NIO_VEHICLE_API_METHOD` | process.env.NIO_VEHICLE_API_METHOD ?? process.env.NIO_API_METHOD ?? "GET"（toUpperCase） | scripts/nio-api.ts | — |
| `NIO_API_BODY` | `NIO_VEHICLE_API_BODY` | process.env.NIO_VEHICLE_API_BODY?.trim() \|\| process.env.NIO_API_BODY?.trim() \|\| undefined | scripts/nio-api.ts | truthy 回退：空串会继续取别名。 |
| `NIO_API_HEADERS` | `NIO_VEHICLE_API_HEADERS` | process.env.NIO_VEHICLE_API_HEADERS ?? process.env.NIO_API_HEADERS | scripts/nio-api.ts, scripts/nio-widget.ts, scripts/fetch-vehicle.ts | JSON 对象合并到请求头。 |
| `NIO_API_SIGN` | `NIO_VEHICLE_API_SIGN` | process.env.NIO_VEHICLE_API_SIGN ?? process.env.NIO_API_SIGN（trim） | scripts/nio-widget.ts | 需与 NIO_API_TIMESTAMP 成对使用。 |
| `NIO_API_TIMESTAMP` | `NIO_VEHICLE_API_TIMESTAMP` | process.env.NIO_VEHICLE_API_TIMESTAMP ?? process.env.NIO_API_TIMESTAMP（trim） | scripts/nio-widget.ts | — |
| `NIO_ACCESS_TOKEN` | `NIO_VEHICLE_ACCESS_TOKEN` | 车辆：NIO_VEHICLE_ACCESS_TOKEN ?? NIO_ACCESS_TOKEN；widget：再追加 NIO_VEHICLE_AUTHORIZATION ?? NIO_AUTHORIZATION；签到/换电在各自 Token 缺省时回退 NIO_ACCESS_TOKEN | scripts/nio-api.ts, scripts/nio-widget.ts, scripts/nio-checkin.ts, scripts/nio-change.ts, src/lib/api-status.ts | 不同 loader 的回退链不同，见 resolution。 |
| `NIO_AUTHORIZATION` | `NIO_VEHICLE_AUTHORIZATION` | widget 头 token 链：NIO_VEHICLE_ACCESS_TOKEN ?? NIO_ACCESS_TOKEN ?? NIO_VEHICLE_AUTHORIZATION ?? NIO_AUTHORIZATION | scripts/nio-widget.ts | 仅在 widget 请求头路径参与。 |
| `NIO_COOKIE` | `NIO_VEHICLE_COOKIE` | process.env.NIO_VEHICLE_COOKIE ?? process.env.NIO_COOKIE | scripts/nio-widget.ts | widget 请求头 Cookie。 |
| `NIO_USER_AGENT` | `NIO_VEHICLE_USER_AGENT` | process.env.NIO_VEHICLE_USER_AGENT ?? process.env.NIO_USER_AGENT | scripts/nio-api.ts, scripts/nio-widget.ts | 签到的 UA 回退链为 NIO_CHECKIN_USER_AGENT ?? NIO_VEHICLE_USER_AGENT，不回退 NIO_USER_AGENT。 |
| `NIO_SIGN_ALGO` | `NIO_VEHICLE_SIGN_ALGO` | process.env.NIO_VEHICLE_SIGN_ALGO ?? process.env.NIO_SIGN_ALGO ?? "md5_append" | scripts/nio-widget.ts | — |
| `NIO_SIGN_SECRET` | `NIO_VEHICLE_SIGN_SECRET` | process.env.NIO_VEHICLE_SIGN_SECRET ?? process.env.NIO_SIGN_SECRET（trim） | scripts/nio-widget.ts | — |
| `NIO_DEVICE_ID` | `NIO_VEHICLE_DEVICE_ID` | readVehicleEnv("DEVICE_ID")：NIO_VEHICLE_DEVICE_ID ?? NIO_DEVICE_ID；nio-api 模式判断用 \|\| | scripts/nio-widget.ts, scripts/nio-api.ts, scripts/fetch-vehicle.ts, src/lib/api-status.ts | 动态前缀回退别名。 |
| `NIO_ID` | `NIO_VEHICLE_ID` | readVehicleEnv("ID")：NIO_VEHICLE_ID ?? NIO_ID；nio-api 模式判断用 \|\| | scripts/nio-widget.ts, scripts/nio-api.ts, scripts/fetch-vehicle.ts, src/lib/api-status.ts | 动态前缀回退别名。 |
| `NIO_REGION` | `NIO_VEHICLE_REGION` | readVehicleEnv("REGION")：NIO_VEHICLE_REGION ?? NIO_REGION；默认 cn | scripts/nio-widget.ts | 动态前缀回退别名。 |
| `NIO_APP_ID` | `NIO_VEHICLE_APP_ID` | readVehicleEnv("APP_ID")：NIO_VEHICLE_APP_ID ?? NIO_APP_ID；默认 10002 | scripts/nio-widget.ts | 动态前缀回退别名。 |
| `NIO_LANG` | `NIO_VEHICLE_LANG` | readVehicleEnv("LANG")：NIO_VEHICLE_LANG ?? NIO_LANG；默认 zh-CN | scripts/nio-widget.ts | 动态前缀回退别名。 |
| `NIO_APP_VER` | `NIO_VEHICLE_APP_VER` | readVehicleEnv("APP_VER")：NIO_VEHICLE_APP_VER ?? NIO_APP_VER；默认 6.5.3 | scripts/nio-widget.ts | 与换电参数 NIO_CHANGE_NIO_APP_VERSION 无关。 |
| `NIO_WIDGET_FUNCTIONS` | `NIO_VEHICLE_WIDGET_FUNCTIONS` | readVehicleEnv("WIDGET_FUNCTIONS")：NIO_VEHICLE_WIDGET_FUNCTIONS ?? NIO_WIDGET_FUNCTIONS | scripts/nio-widget.ts | 动态前缀回退别名。 |
| `NIO_WIDGET_SIZE` | `NIO_VEHICLE_WIDGET_SIZE` | readVehicleEnv("WIDGET_SIZE")：NIO_VEHICLE_WIDGET_SIZE ?? NIO_WIDGET_SIZE；默认 medium | scripts/nio-widget.ts | 动态前缀回退别名。 |

## 4. 配置 API 与敏感值遮罩

### 4.1 接口

- `GET /api/config`：返回 `{ ok: true, path, vehicle, change, general, map }`；`path` 为 `getEnvFilePath()`（`NIO_ENV_FILE ?? path.join(path.resolve(process.cwd()), "deploy", ".env")`）。返回前经 `maskConfigSections(loadEnvSections())` 遮罩。桌面端 `/api/config` 与 `/api/config/*` 同样由 `scripts/app-server.ts` 映射到同一处理器。
- `PUT /api/config/vehicle`、`/api/config/change`、`/api/config/tray`、`/api/config/map`：分别只接收 `VEHICLE_ENV_KEYS`、`CHANGE_ENV_KEYS`、`TRAY_ENV_KEYS`、`MAP_ENV_KEYS` 中的键；没有 `/api/config/general` 写入口。
- 请求体上限 `MAX_CONFIG_BODY_BYTES = 256 * 1024`（262144 字节），超限返回 `413 { ok:false, error:"请求体过大" }`。
- 只写入字符串值，且忽略等于掩码占位符的字段；若全部字段都是占位符，返回 `200 { ok:true, updated:[] }`；若没有任何可更新字段，返回 `400 { ok:false, error:"没有可更新的字段" }`；成功返回 `{ ok:true, updated:[...] }`。
- 写入使用 `applyEnvUpdates` + `writeEnvFileAtomic`（保留注释与顺序，缺失键追加到末尾），随后 `loadEnv({ path, override:true })` 重载。

### 4.2 遮罩规则

- 占位符：`MASKED_CONFIG_VALUE = "••••••••"`（8 个 U+2022 BULLET，长度 8）。
- 敏感键规则：`MASKED_KEY_SUFFIX = /_(TOKEN|URL|KEY|CODE|BODY|MOBILEINFO|WEBHOOK|BLACKBOX)$/`，仅对**非空值**替换为占位符；空值保持为空，避免前端误判“已配置”。
- 遮罩只作用于 `loadEnvSections()` 返回的 `vehicle` / `change` / `general` / `map` 四段；不在四段数组中的键（`NIO_ALERT_*`、`NIO_STOCK_WATCH_*`、`NIO_CHECKIN_USER_AGENT`、`NIO_CHROMIUM_PATH`、`NIO_CHANGE_COOKIE`、`NIO_CHANGE_API_HEADERS` 等）不会被该接口返回。

| 配置段 | 会被遮罩的键（非空值） | 不遮罩的示例 |
| --- | --- | --- |
| vehicle | `NIO_VEHICLE_API_URL`、`NIO_VEHICLE_ACCESS_TOKEN`、`NIO_MYSTERY_BOX_BLACKBOX`、`NIO_NOTIFY_WEBHOOK`、`NIO_CHECKIN_API_URL`、`NIO_CHECKIN_ACCESS_TOKEN`、`NIO_VEHICLE_STATUS_URL`、`NIO_JOURNEY_API_URL`、`NIO_DAILY_API_URL`、`NIO_VEHICLE_EXTRA_TOKEN` | NIO_VEHICLE_USER_AGENT、NIO_VEHICLE_API_METHOD、NIO_VEHICLE_POLL_DRIVING_SEC、NIO_VEHICLE_POLL_DAY_SEC、NIO_VEHICLE_POLL_NIGHT_SEC、NIO_CHECKIN_AUTO、NIO_CHECKIN_RANDOM、NIO_RADIO_CHECKIN_AUTO、NIO_WELFARE_AUTO_COMPENSATE、NIO_WELFARE_AUTO_CLAIM、NIO_WELFARE_AUTO_CLAIM_CENTER、NIO_WELFARE_AUTO_BROWSE、NIO_GROUP_BOX_AUTO_RECEIVE、NIO_GROUP_BOX_LINKS、NIO_LANDING_BOX_AUTO_OPEN、NIO_ACTIVITY_AUTO_CHECKIN、NIO_ACTIVITY_IDS、NIO_MYSTERY_BOX_AUTO_OPEN、NIO_MYSTERY_BOX_CHANNEL、NIO_MYSTERY_BOX_APPVER、NIO_MYSTERY_BOX_DEVICE_ID |
| change | `NIO_CHANGE_API_URL`、`NIO_CHANGE_ACCESS_TOKEN`、`NIO_CHANGE_MOBILEINFO`、`NIO_CHANGE_API_BODY` | NIO_CHANGE_USER_AGENT、NIO_CHANGE_API_METHOD、NIO_CHANGE_API_MODE、NIO_CHANGE_POLL_INTERVAL |
| general | — | NIO_POLL_INTERVAL、NIO_TRAY_DISPLAY、WEB_PORT |
| map | `NIO_AMAP_WEB_SERVICE_KEY`、`NIO_AMAP_JS_KEY`、`NIO_AMAP_JS_SECURITY_CODE` | — |

## 5. 轮询、提醒与托盘

### 5.1 轮询与调度

- **车辆**：`parsePollSec` 下限 `15` 秒；默认行驶 `900s` / 白天 `1800s` / 夜间 `3600s`；白天为本地时间 09:00–17:00（含 17:00 整分），夜间为其余时间；`vehicle_state === 1` 视为行驶中并优先于昼夜；若 `fota_status` 为非 0 数字则固定 `120` 秒（系统更新中，覆盖行驶/昼夜）。
- **换电**：优先 `NIO_CHANGE_POLL_INTERVAL`（非空时解析），为空时回退 `NIO_POLL_INTERVAL`；默认 `86400s`，同样使用 15 秒下限。
- **调度器下限**：`scripts/fetch-server.ts` 以 `Math.max(15, intervalSec)` 作为等待下限。
- **库存监控**：`NIO_STOCK_WATCH_POLL_SEC` 默认 `300s`、最小 `60s`。
- **签到**：每日 09:00；`NIO_CHECKIN_RANDOM=1` 时在 09:00–22:00 内按日期取稳定随机时刻；重试冷却 300 秒、最多 4 次尝试。`NIO_CHECKIN_AUTO` 仅在 `"1"` 时提交签到，否则只查询状态；`NIO_RADIO_CHECKIN_AUTO="1"` 时在自动/强制签到后执行 NIO Radio 收听签到。
- **福利**：调度间隔 1800 秒（30 分钟）；领奖与开盒失败重试冷却 21600 秒（6 小时）；`openedBoxes` 最多保留 50 条。
- **前端**：车辆轮询边界检查 60 秒；可见性 API 最小刷新 5 分钟；拉取元数据陈旧阈值 90 秒。

### 5.2 车况规则提醒

- `NIO_ALERT_LOW_SOC`：默认 20%，最小 0，0 关闭低电量提醒；负数或非数值回退 20。`soc <= 阈值` 且非充电中（`charge_state !== 1`）时触发。
- `NIO_ALERT_COOLDOWN_MIN`：默认 360 分钟，要求 > 0 的有限数字（无整数下限，如 0.5 分钟合法）；`<= 0` 或非数值回退 360 分钟。
- 胎压/胎温常量（无环境变量）：压力正常区间 2.2–3.4 bar，胎温上限 75°C；压力为 0 的占位值忽略。
- 告警种类：`low_battery`、`unlocked`（驻车/充电中、未上锁且门盖均关闭）、`charge_complete`（仅在刚进入完成状态时提醒一次，`cooldownMs = null`）、`tyre`。
- 同一条件持续存在时，首次进入或超过冷却时间后再次提醒；状态文件为数据目录下 `vehicle-alerts.json`。提醒写入拉取日志并经 `NIO_NOTIFY_WEBHOOK` 推送；Electron 另发系统通知。

### 5.3 `NIO_TRAY_DISPLAY`

- 合法值：`soc、range、actual_range、vehicle_state、mileage、orders`；分隔符 `,`；默认 `soc,range`。
- 解析：按逗号切分并 trim；忽略未知项；过滤后为空则回退默认值。空值/未设置同样使用默认值。
- `electron/status.ts` 与 `scripts/tray-panel.ts` 从 `config.env` 解析该键后传给 `parseTrayDisplay`。

## 6. 配置位置与加载优先级

### 6.1 配置位置

| 位置 | 用途 | 说明 |
| --- | --- | --- |
| `deploy/.env.example` | 模板（三个核心位置之一） | `deploy/setup.sh` 首次复制为 `deploy/.env`；Electron 打包为 `resources/config.env.example`（electron-builder extraResources） |
| `deploy/.env` | 服务端/Docker/CLI 运行时配置 | `NIO_ENV_FILE` 未设置且 `getEnvFilePath()` 的默认为 `<cwd>/deploy/.env`；Docker fetcher 挂载为 `/app/deploy/.env` 并设置 `NIO_ENV_FILE=/app/deploy/.env` |
| Electron `config.env` | 桌面端配置（三个核心位置之一） | `path.join(app.getPath("userData"), "config.env")`；首次启动按 `resources/config.env.example` → `appPath/deploy/.env.example` → `appPath/config.env.example` 顺序复制，仍找不到则写入内置最小配置。旧版 `nio-dash-plus` 用户目录在未设置 `NIO_SKIP_LEGACY_MIGRATION=1` 时一次性迁移 |
| `apps/session` `config.env` | Docker 会话版配置（三个核心位置之一） | `/data/profiles/<profile>/config.env`，由 `apps/session/workspace.ts` 在登录后传给 `createAppServices` |

配置文件格式为 `KEY=VALUE` 行：忽略空行与 `#` 注释；值支持双引号（解析 \n、\"、\\）与单引号；写回时去除换行，遇到空白、`#`、引号、逗号或以 `{` 开头的值会加双引号。Electron 启动时会把模板占位（`NIO_VEHICLE_ACCESS_TOKEN=你的BearerToken`、`NIO_CHANGE_ACCESS_TOKEN=你的BearerToken`、`NIO_CHANGE_COOKIE=tgw_l7_route=你的cookie`）清空。

### 6.2 加载优先级

| 入口 | 启动加载顺序 | 生效优先级 | 说明 |
| --- | --- | --- | --- |
| `app-server`（Electron / apps/session） | 先设置 `NIO_DATA_DIR`、`NIO_ENV_FILE`，再 `loadEnv({ path: opts.envFile, override: true })` | config.env 文件 > 已有 `process.env` | 文件中出现的键覆盖进程环境；未出现的键保留进程环境。PUT 配置保存后再次 `override:true` 重载 |
| `fetch-all.ts` | 依次 `loadEnv(deploy/.env)`、`loadEnv(.env)`，均 `override:false` | 已有 `process.env` > `deploy/.env` > `.env` | PUT `/config/*` 后改为按 `override:true` 依次重载 `deploy/.env`、`.env`，此时 `.env` > `deploy/.env` > 进程环境（见 §9） |
| 直接 CLI（`fetch-vehicle.ts` / `fetch-change.ts` / `fetch-checkin.ts`） | 依次 `loadEnv(deploy/.env)`、`loadEnv(.env)`，均 `override:false` | 已有 `process.env` > `deploy/.env` > `.env` | 与 `fetch-all.ts` 启动阶段一致 |
| `stock-watch.ts` / `quick-auth.ts` 写回后 | `loadEnv({ path: getEnvFilePath(), override: true })` | env 文件 > 进程环境 | 保存配置后立即让新值生效 |
| Electron 托盘读取 | `parseEnvFromFile(config.env)` 传入纯函数 | 仅文件内容 | 不修改 `process.env` |

- `apps/session/workspace.ts` 在登录 profile 变化时，会从 `process.env` 删除 `VEHICLE_ENV_KEYS`、`CHANGE_ENV_KEYS`、`MAP_ENV_KEYS`、`TRAY_ENV_KEYS` 以及 `NIO_STOCK_WATCH_TOKEN`、`NIO_STOCK_WATCH_COOKIE`、`NIO_STOCK_WATCH_POLL_SEC`，随后用新 profile 的 `config.env` 重新加载。
- `deploy/docker-compose.yml`：fetcher 使用 `env_file: .env`，显式 `environment` 为 `NIO_DATA_DIR=/data`、`NIO_POLL_INTERVAL=${NIO_POLL_INTERVAL:-3600}`、`NIO_ENV_FILE=/app/deploy/.env`，并挂载 `./.env:/app/deploy/.env`；web 为 nginx，端口 `${WEB_PORT:-8088}:80`。
- `apps/session/compose.yaml` 固定监听 `127.0.0.1:17861` 并传入 `NIO_WEB_PASSWORD`；`deploy/unraid/compose.yaml` 使用 `NIO_DASH_PORT:-17861`、必填 `NIO_WEB_PASSWORD` 与 `NIO_DASH_SECCOMP`。

## 7. `NIO_APP_MODE` 分支

`NIO_APP_MODE` 由运行壳写入（Electron 启动时设为 `electron`，apps/session 顶部设为 `docker`），CLI/`fetch-all.ts` 通常未设置。

| 模式 | 设置位置 | 行为差异 |
| --- | --- | --- |
| `electron` | `electron/main.ts` | `syncPublicData` 直接返回（不复制 `public/data`）；`quick-auth` 允许写入 Token；库存调度不因无 Cookie 跳过；配置 PUT 后车辆调度立即执行（`rescheduleVehicle(true)`） |
| `docker` | `apps/session/server.ts` | `syncPublicData` 直接返回；`quick-auth` 忽略 Token（不写 Token 也不报“未找到 Bearer Token”，仍可更新 URL）；库存调度在无 Cookie/Token 时跳过 tick；配置 PUT 后车辆调度不立即执行（`rescheduleVehicle(false)`，按剩余间隔等待） |
| 未设置 | — | `syncPublicData` 复制白名单 JSON 到 `<projectRoot>/public/data`；`quick-auth` 允许写入 Token；库存调度正常；配置 PUT 后车辆调度立即执行 |

`docker` 模式下 `NIO_WEB_PASSWORD` 决定访问控制：trim 后非空时启用登录页与 HMAC Cookie；为空时只接受 Host `127.0.0.1:17861` / `localhost:17861`。

## 8. 契约校验与维护

- 校验命令（单独运行）：`node --import tsx --test scripts/env-contract.test.ts scripts/env-config-api.test.ts`；类型检查：`npm run typecheck`。
- `scripts/env-contract.test.ts` 检查：
  1. `env.schema.json` 的必填结构（`version`、`generatedFrom`、`groups`、`variables`、`aliases`、`dynamicPrefixes`、`mask`）及字段类型；
  2. 扫描 `scripts/`、`electron/`、`src/`、`apps/`、`deploy/` 中所有字面 `process.env.NIO_*`（排除 `*.test.ts`、`node_modules`、`dist`），每个键必须命中 `variables`、`aliases` 或 `dynamicPrefixes` 主前缀；同时扫描模板式动态前缀与 `readVehicleEnv` / `readChangeEnv` 调用后缀；
  3. `scripts/env-file.ts` 的 `VEHICLE_ENV_KEYS` / `CHANGE_ENV_KEYS` / `GENERAL_ENV_KEYS` / `TRAY_ENV_KEYS` / `MAP_ENV_KEYS` 与 schema 的配置段成员逐键一致；
  4. `deploy/.env.example` 的所有键（含注释行里作为示例的 `NIO_ALERT_*`、`NIO_STOCK_WATCH_*` 等）与 `src/lib/env-config.ts` 的表单字段键全覆盖；
  5. 遮罩占位符、轮询下限/默认值、告警默认值与源码常量一致。
- 允许列表：`ENV_SCAN_ALLOWLIST` 仅登记测试专用键 `NIO_SHADOW_NOW` / `NIO_SHADOW_PRELOAD`（`scripts/shadow-preload.ts` 影子回放预加载器的固定时钟输入与生效标记，只在测试/回放命令中通过 `--import` 使用，不属于应用配置契约），并在测试中逐项写明原因；运行期变量已纳入 schema 的 `runtime` 组，因此无需跳过。禁止按前缀或通配符放宽扫描。
- 新增/修改变量的顺序：更新读取代码 → 在 `env.schema.json` 登记（若进入 `/api/config` 还需加入 `env-file.ts` 对应数组与 `src/lib/env-config.ts` 字段）→ 更新本文档 → 运行上述测试与 `npm run typecheck`。

## 9. 已知边界

- `fetch-all.ts` 启动时进程环境优先（`override:false`），但 PUT 配置后按 `override:true` 依次重载 `deploy/.env` 与 `.env`，此时 `.env` 会覆盖 `deploy/.env`；这是现有代码行为，不在本次冻结中修改。
- `NIO_CHANGE_API_BASE` 在 `scripts/nio-change.ts` 模块加载时读取一次，运行中改值需重启进程。
- `NIO_CHANGE_NIO_APP_VERSION` 来自 `readChangeEnv("NIO_APP_VERSION")`，命名保留历史原样，勿与车辆参数 `NIO_VEHICLE_APP_VER` / `NIO_APP_VER` 混淆。
- `NIO_CHECKIN_AUTO` 在模板中默认 `1`（新配置自动签到），但代码只在值严格为 `"1"` 时提交；旧配置缺少该键时只查询。README 已说明此行为。
- 使用 `??` 的兼容别名在变量为空字符串时不会回退；使用 `||` 的配置存在性判断（如 `fetch-vehicle.ts`、`NIO_VEHICLE_API_BODY`）会回退。选择新键时注意语义差异。
- `NIO_MYSTERY_BOX_PAGE_URL` 与 `NIO_STOCK_WATCH_URL` 因以 `_URL` 结尾被标记为敏感；若未来加入 `/api/config` 四段数组，遮罩规则会自动生效。
- `NIO_CHANGE_API_HEADERS` 的 `JSON.parse` 没有 `try/catch`（`scripts/nio-change.ts`），非法 JSON 会直接抛错；`NIO_VEHICLE_API_HEADERS` / `NIO_CHECKIN_API_HEADERS` 有显式或局部错误处理。
- 本文件与 `env.schema.json` 是同一契约的两个视图；以测试同时校验两者为准。
