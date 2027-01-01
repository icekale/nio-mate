# 环境变量与配置契约

机器可读版本见 [env.schema.json](env.schema.json)。`scripts/contracts.test.ts` 保证代码读取的每个 `NIO_*` 变量都列在这里，且这里的每个变量都仍被读取；`crates/nio-mated/tests/settings_routes.rs` 保证设置接口提供的字段与本契约一致。

## 1. 配置文件与优先级

- 桌面端：数据目录下的 `config.env`。Docker：`/data/settings.env`，各账号的签到、领奖开关在 `/data/profiles/<账号>/account.env`。`NIO_ENV_FILE` 可指定固定路径。
- 文件中的值优先于进程环境变量。每次任务运行时重新读取，保存后无需重启。
- 格式为 `KEY=VALUE`，忽略空行和 `#` 注释。含空白、`#`、引号、逗号或以 `{` 开头的值会加双引号，并转义 `"` 和 `\`。
- 布尔开关仅 `1` 表示开启，另有说明的除外。轮询间隔不小于 15 秒，无效值使用默认值。

## 2. 设置接口

- `GET /api/config` 返回 `vehicle`、`change`、`general`、`map`、`mqtt`、`alerts` 六段。`PUT /api/config/{vehicle|change|tray|map|mqtt|alerts}` 只接受对应段的字段，请求体上限 256 KB。
- 名称以 `_TOKEN`、`_URL`、`_KEY`、`_CODE`、`_BODY`、`_MOBILEINFO`、`_WEBHOOK`、`_BLACKBOX` 结尾且非空的值显示为 `••••••••`。提交该占位符表示不修改。

## 3. 变量

### 3.1 车辆与车况

可在设置页面修改：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_VEHICLE_API_URL` | 是 | （空） | 手动模式完整请求 URL（含 sign / timestamp）；留空时走蔚来账号会话或 widget 模式。 | crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/components/EnvConfigForm.tsx<br>src/lib/api-status.ts<br>src/lib/auth-slots.ts<br>src/lib/env-config.ts |
| `NIO_VEHICLE_ACCESS_TOKEN` | 是 | （空） | Authorization Bearer Token；签到与换电在各自 Token 缺省时回退到此值。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/api-status.ts<br>src/lib/env-config.ts |
| `NIO_VEHICLE_USER_AGENT` | 否 | — | 缺省时 nio-api / widget / 签到各用内置 UA；组件模式与 RVS 模式内置 UA 不同。 | crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_VEHICLE_API_METHOD` | 否 | `GET` | 统一转大写；非 GET/HEAD 且提供 body 时自动补 Content-Type: application/json。 | crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_VEHICLE_POLL_DRIVING_SEC` | 否 | `900` | 最小值 15；vehicle_state === 1（行驶中）时使用。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/lib/env-config.ts<br>src/lib/poll-schedule.ts |
| `NIO_VEHICLE_POLL_DAY_SEC` | 否 | `1800` | 最小值 15；非行驶且本地时间 09:00–17:00（含 17:00 整分）使用。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src-tauri/src/migration.rs<br>src/lib/env-config.ts<br>src/lib/poll-schedule.ts |
| `NIO_VEHICLE_POLL_NIGHT_SEC` | 否 | `3600` | 最小值 15；非行驶且夜间 17:01–08:59 使用。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/lib/env-config.ts<br>src/lib/poll-schedule.ts |
| `NIO_DRIVE_TRACKING` | 否 | `1` | 除 "0" 外均视为开启：记录账号里的每辆车（关闭时只读取选中的车）；行驶间隔不超过 60 秒，其他时间不超过 300 秒；连续 3 次拉取失败后恢复为配置的间隔。仅 Rust 服务执行。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/fetch.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts<br>src/lib/poll-schedule.ts |
| `NIO_PAUSED_CARS` | 否 | （空） | 暂停自动读取的车辆 id，逗号分隔；这些车不再定时采样，手动刷新仍读取一次，换电订单不受影响。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_CHECKIN_AUTO` | 否 | `1` | 模板默认 1；仅 "1" 提交每日签到并领取日签卡，缺省/旧配置按只查询状态处理。 | crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_CHECKIN_RANDOM` | 否 | `0` | 在 09:00–22:00 内按日期稳定取随机时刻。 | crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_RADIO_CHECKIN_AUTO` | 否 | `0` | NIO Radio 每日收听签到与日历奖励领取。 | crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_WELFARE_AUTO_COMPENSATE` | 否 | `0` | 仅在官方标记可补签时自动补签（消耗补签卡）。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_WELFARE_AUTO_CLAIM` | 否 | `0` | 自动领取明确可领取的福利奖励。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_WELFARE_AUTO_CLAIM_CENTER` | 否 | `0` | 自动领取任务中心与已加入社群中已达成未领取的奖励。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_WELFARE_AUTO_BROWSE` | 否 | `0` | 自动完成可纯上报的任务：除文章/视频浏览外，还包含分享海报（`posterId` 任务领取后上报 `share_poster`）与落地页浏览（`pageCode` 任务先领取再上报 `general_layout` 并校验进度）；需真实充电、灵活升级或门店扫码的任务不尝试。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_WELFARE_AUTO_DAILY` | 否 | `0` | 自动完成福利广场附加项：惊喜商城 `life_view` 当日打卡（只在 `today_check_in` 明确为否时上报，一天最多 3 次，至少隔 3 小时）、领取日签卡（与 `NIO_CHECKIN_AUTO` 同一段代码，在手机上签到的也领）、确认待发奖励弹窗（`reward/pending` → `reward/ack`）。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/accounts.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_GROUP_BOX_AUTO_RECEIVE` | 否 | `0` | 自动领取群聊盲盒，链接来自 NIO_GROUP_BOX_LINKS。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_GROUP_BOX_LINKS` | 否 | （空） | 逗号或空白分隔；支持群盲盒链接或 group_id:instance_id[:plan_id]。不匹配遮罩后缀，但内容含群/盲盒标识。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_LANDING_BOX_AUTO_OPEN` | 否 | `0` | 自动打开活动落地页盲盒。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_ACTIVITY_AUTO_CHECKIN` | 否 | `0` | 仅对已报名活动自动签到，不做活动报名。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_ACTIVITY_IDS` | 否 | （空） | 活动集合 id，逗号或空白分隔；留空时从活动列表自动发现线上活动（前 3 页）。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_MYSTERY_BOX_AUTO_OPEN` | 否 | `0` | 自动打开福利奖励里的盲盒。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_MYSTERY_BOX_CHANNEL` | 否 | `Android` | 值为 iOS（忽略大小写）时用 iOS；其他值或未设置均为 Android。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_MYSTERY_BOX_BLACKBOX` | 是 | （空） | 手工填写的同盾 Black-Box（会过期）。Docker 版自动开盲盒必须填写；Mac 端不填则自动生成。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_MYSTERY_BOX_APPVER` | 否 | — | 可选，开盒请求额外附带 App 版本；H5 流程默认不带。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MYSTERY_BOX_DEVICE_ID` | 否 | — | 可选，开盒请求额外附带设备号；H5 流程默认不带。 | crates/nio-mated/src/welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_ONVO_DAILY_AUTO` | 否 | `0` | 乐道账号每天 9 点后自动刮「每日乐到」的卡并领取奖品。 | crates/nio-mated/src/accounts.rs<br>crates/nio-mated/src/onvo_welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/OnvoDaily.tsx<br>src/lib/checkin-settings.ts<br>src/lib/env-config.ts |
| `NIO_ONVO_AUTO_CLAIM` | 否 | `0` | 乐道账号自动领取福利中心里可领取的奖励。 | crates/nio-mated/src/accounts.rs<br>crates/nio-mated/src/onvo_welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/OnvoDaily.tsx<br>src/lib/checkin-settings.ts<br>src/lib/env-config.ts |
| `NIO_FIREFLY_CHECKIN_AUTO` | 否 | `0` | 萤火虫账号每天 9 点后自动签到。 | crates/nio-mated/src/accounts.rs<br>crates/nio-mated/src/firefly_welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/TaskPanel.tsx<br>src/lib/checkin-settings.ts<br>src/lib/env-config.ts |
| `NIO_FIREFLY_BROWSE_AUTO` | 否 | `0` | 萤火虫账号每天 9 点后自动完成萤光赛季里的浏览任务。 | crates/nio-mated/src/accounts.rs<br>crates/nio-mated/src/firefly_welfare.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/FireflySeason.tsx<br>src/lib/checkin-settings.ts<br>src/lib/env-config.ts |
| `NIO_NOTIFY_WEBHOOK` | 是 | （空） | 签到、福利结果、各种提醒和月报的推送地址；飞书/企业微信/钉钉自动匹配消息体，否则发通用 JSON。 | crates/nio-mated/src/push.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/AlertSettingsPanel.tsx<br>src/lib/env-config.ts |
| `NIO_CHECKIN_API_URL` | 是 | （空） | 签到状态查询 GET 地址；留空或包含 /award_cn/checkin 时用内置 DEFAULT_CHECKIN_URL。 | crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/api-status.ts<br>src/lib/auth-slots.ts<br>src/lib/env-config.ts |
| `NIO_CHECKIN_ACCESS_TOKEN` | 是 | （空） | 签到 Token；缺省时依次回退 NIO_VEHICLE_ACCESS_TOKEN、NIO_ACCESS_TOKEN。 | crates/nio-mated/src/checkin.rs<br>crates/nio-mated/src/fetch.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/api-status.ts<br>src/lib/env-config.ts |
| `NIO_VEHICLE_STATUS_URL` | 是 | （空） | 车况整包补充接口 URL；仅在已登录且 URL 属于当前车辆时合并。 | crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/vehicle_extra.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/auth-slots.ts<br>src/lib/env-config.ts |
| `NIO_JOURNEY_API_URL` | 是 | （空） | 最近行程补充接口 URL。 | crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/vehicle_extra.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/auth-slots.ts<br>src/lib/env-config.ts |
| `NIO_DAILY_API_URL` | 是 | （空） | 当日里程补充接口 URL。 | crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/vehicle_extra.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/auth-slots.ts<br>src/lib/env-config.ts |
| `NIO_VEHICLE_EXTRA_TOKEN` | 是 | （空） | 补充接口 Bearer Token；未配置时沿用车辆 Token。 | crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |

仅通过文件或环境变量设置：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_VEHICLE_ID` | 否 | — | widget 参数必填（缺失抛 NIO_VEHICLE_ID 未设置）；与 DEVICE_ID 同时存在可触发 widget 模式。 | crates/nio-mated/src/lib.rs |

### 3.2 换电与服务订单

可在设置页面修改：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_CHANGE_API_URL` | 是 | （空） | 换电/服务订单完整请求 URL；空值与 NIO_CHANGE_API_MODE 决定 cursor/raw/params 模式。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/components/EnvConfigForm.tsx<br>src/lib/api-status.ts<br>src/lib/auth-slots.ts<br>src/lib/env-config.ts |
| `NIO_CHANGE_ACCESS_TOKEN` | 是 | （空） | 换电 Token；请求时按 NIO_CHANGE_ACCESS_TOKEN → NIO_ACCESS_TOKEN → NIO_VEHICLE_ACCESS_TOKEN 去重依次尝试。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/api-status.ts<br>src/lib/env-config.ts |
| `NIO_CHANGE_USER_AGENT` | 否 | `NextevCar/6.3.0 (com.do1.WeiLaiApp; build:2586; iOS 26.2.1)` | 缺省用内置 NextevCar UA；空字符串时因 \|\| 也回退内置 UA。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_CHANGE_MOBILEINFO` | 是 | — | 仅在显式非空时发送 mobileinfo 请求头。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_CHANGE_API_METHOD` | 否 | `POST` | 统一转大写；GET/HEAD 不带 body，其余缺省 body 为 {}。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_CHANGE_API_BODY` | 是 | `{}` | 先 trim；空串回退 {}（每次请求发送请求体前转换）。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `NIO_CHANGE_API_MODE` | 否 | — | 缺省或 cursor 走 App 游标翻页；raw 关闭游标且不回填；params 走旧参数分页/回填。 | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/ApiSettings.tsx<br>src/lib/api-status.ts<br>src/lib/env-config.ts |
| `NIO_CHANGE_POLL_INTERVAL` | 否 | `86400` | 最小值 15；非空时作为换电拉取间隔；空/缺省回退 NIO_POLL_INTERVAL。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/App.tsx<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |

仅通过文件或环境变量设置：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_CHANGE_API_BASE` | 否 | `https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder` | 模块加载时读取一次；buildChangeUrlWithPaging 的基址，运行中修改需重启进程。 | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_API_HEADERS` | 是 | — | JSON 对象合并到换电请求头；JSON.parse 无 try/catch，非法 JSON 直接抛错。 | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_COOKIE` | 是 | — | 经 readChangeEnv("COOKIE") 读取；Electron 首次启动会把模板占位 tgw_l7_route=你的cookie 清空。 | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_HASH_TYPE` | 否 | `sha256` | 非空时 buildChangeUrl 走 params 模式，usesLedgerBackfill 也视为显式配置。 | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_LANG` | 否 | `zh` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_REGION` | 否 | `US` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_TZ_OFFSET` | 否 | `28800` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_NIO_APP_VERSION` | 否 | `6.5.3` | 代码里参数名为 nioAppVersion；前缀拼接后变量名即 NIO_CHANGE_NIO_APP_VERSION。 | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_APP_VERSION` | 否 | `5.31.0` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_ORDER_CONF_VERSION` | 否 | `5.31.0` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_APP_VER` | 否 | `6.5.3` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_OFFSET` | 否 | `0` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_LIMIT` | 否 | `200` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_ORDER_TYPES` | 否 | `pe_shaman,pe_shaman_change,service_pe_discharge,battery_flexible_upgrade,nsom_so_maintenance,nsom_so_chauffeur,chauffeur_vehicle_delivery,so_case_accident` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_IN_PROGRESS_STATUS` | 否 | `false` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_PAGINATION_METHOD` | 否 | `2` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_ACCEPT` | 否 | `application/json, text/plain, */*` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_ACCEPT_ENCODING` | 否 | `identity` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_ACCEPT_LANGUAGE` | 否 | `zh-CN,zh-Hans;q=0.9` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_CONTENT_TYPE` | 否 | `application/json` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_CONNECTION` | 否 | `keep-alive` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_ORIGIN` | 否 | `null` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_PRIORITY` | 否 | `u=3, i` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_SEC_FETCH_DEST` | 否 | `empty` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_SEC_FETCH_MODE` | 否 | `cors` | — | crates/nio-mated/src/change.rs |
| `NIO_CHANGE_SEC_FETCH_SITE` | 否 | `cross-site` | — | crates/nio-mated/src/change.rs |

### 3.3 通用与托盘

可在设置页面修改：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_POLL_INTERVAL` | 否 | `3600` | 最小值 15；兼容回退：仅在 NIO_CHANGE_POLL_INTERVAL 为空时作为换电间隔；缺省或非法时 getChangePollIntervalSec 回退 86400。 | crates/nio-fetch/src/poll.rs<br>crates/nio-mated/src/workspace.rs<br>src/App.tsx<br>src/lib/env-config.ts |
| `NIO_TRAY_DISPLAY` | 否 | `soc,range` | 逗号分隔；合法项 soc, range, actual_range, vehicle_state, mileage, orders；未知项丢弃，全部无效回退默认。general（GET）与 tray（PUT /api/config/tray）共用此键。 | crates/nio-mated/src/workspace.rs<br>src-tauri/src/main.rs<br>src/components/ApiSettings.tsx<br>src/lib/env-config.ts |
| `WEB_PORT` | 否 | `8088` | 非 NIO_ 前缀但属于 general 配置段的唯一键；应用进程不读取，仅 docker-compose 端口映射（${WEB_PORT:-8088}:80）与部署脚本使用。 | crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |

### 3.4 地图

可在设置页面修改：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_AMAP_WEB_SERVICE_KEY` | 是 | （空） | 高德 Web 服务 Key，可选；填写后 /api/geocode/reverse 改用高德，否则用 OpenStreetMap。 | crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_PLACE_NAMES` | 否 | `1` | 除 "0" 外均视为开启：每 10 分钟最多查询一个最近 7 天内、围栏外且还没有地名的停车地点，并向蔚来充电地图查询还没有位置的换电站（只发送站名），并下载行程途经地区的地形数据来计算爬升（只看得出是哪一块约 100 公里见方的地区），并向 Open-Meteo 查询以前行程的气温（只发送约 10 公里精度的起终点位置和月份）。 | crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |

### 3.4.1 MQTT

可在设置页面修改，主题和载荷见 [mqtt.md](mqtt.md)：

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_MQTT_ENABLED` | 否 | `0` | 仅为 "1" 时启用：把账号里每辆车的状态和事件发布到 MQTT。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MQTT_URL` | 否 | （空） | MQTT 服务器地址，mqtt:// 或 mqtts://，默认端口 1883 / 8883；无效时不连接。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MQTT_USERNAME` | 否 | （空） | MQTT 用户名，可空。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MQTT_PASSWORD` | 是 | （空） | MQTT 密码，可空。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MQTT_TOPIC_PREFIX` | 否 | `nio_mate` | 主题前缀，只允许字母、数字、_、-、/。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MQTT_DISCOVERY_PREFIX` | 否 | `homeassistant` | Home Assistant 自动发现的前缀；设为空字符串时不发送自动发现。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_MQTT_PUBLISH_SEC` | 否 | `60` | 每辆车两次发布的最短间隔（秒），10–3600。 | crates/nio-mated/src/mqtt.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |

### 3.5 运行与部署

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_ENV_FILE` | 否 | — | 配置文件路径覆盖；没有设置时是 <NIO_DATA_DIR>/settings.env。桌面壳设为数据目录下的 config.env。 | crates/nio-mated/src/accounts.rs<br>src-tauri/src/supervisor.rs |
| `NIO_DATA_DIR` | 否 | — | 数据根目录；缺省 path.join(NIO_PROJECT_ROOT ?? cwd, "data")；有登录会话时子目录切到 <父目录>/profiles/<profile>/<vehicleId\|account>。 | crates/nio-mated/src/lib.rs<br>crates/nio-mated/src/quick_auth.rs<br>crates/nio-store/src/lib.rs<br>src-tauri/src/supervisor.rs |
| `NIO_KEYS_DIR` | 否 | `/keys` | Docker 会话密钥目录，读取 session.key 解密 /data/session.enc。 | crates/nio-mated/src/lib.rs<br>src-tauri/src/supervisor.rs |
| `NIO_APP_MODE` | 否 | — | desktop \| docker \| 未设置；由桌面壳写入。Docker 中存在加密会话时按 docker 处理。 | crates/nio-mated/src/fetch.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/supervisor.rs |
| `NIO_WEB_PASSWORD` | 是 | （空） | 管理员的访问密码。第一次出现时用它创建账户 owner.json，已登录的设备不掉线；以后值改变时重设密码，值不变时不起作用。为空且没有账户时，只有本机用 localhost 打开才照常使用（经过反向代理的不算），局域网只能在没有任何记录时创建账户。桌面版忽略。见 ADR 0042。 | .github/workflows/ci.yml<br>crates/nio-api/src/guards.rs<br>crates/nio-mated/src/lib.rs |
| `NIO_SKIP_LEGACY_MIGRATION` | 否 | `0` | 仅 "1" 跳过从相邻 nio-dash-plus 用户目录复制旧数据。 | src-tauri/src/main.rs |
| `NIO_DESKTOP_NOTIFY_FILE` | 否 | （空） | 仅桌面壳设置：库存与车况提醒追加到该 JSON 队列，由桌面壳发送系统通知。 | crates/nio-mated/src/stock_watch.rs<br>crates/nio-mated/src/vehicle_alerts.rs<br>src-tauri/src/supervisor.rs |
| `NIO_DASH_PORT` | 否 | `17861` | 仅 deploy/unraid/compose.yaml 端口映射插值使用，应用代码不读取。 | deploy/unraid/compose.yaml |
| `NIO_WEB_DIR` | 否 | `/app/web` | 静态资源目录；Docker 为 /app/web，桌面端由 Tauri 壳指向打包后的 web 资源。 | crates/nio-mated/src/lib.rs<br>src-tauri/src/supervisor.rs |
| `NIO_PORT` | 否 | `17861` | nio-mated 监听端口。 | crates/nio-mated/src/lib.rs<br>src-tauri/src/supervisor.rs |
| `NIO_BIND_HOST` | 否 | `0.0.0.0` | nio-mated 绑定地址；桌面端固定为本机回环地址。 | crates/nio-api/src/server.rs<br>src-tauri/src/supervisor.rs |
| `NIO_PROFILE` | 否 | `default` | 没有登录会话时使用的账号目录名。 | crates/nio-mated/src/lib.rs |
| `NIO_BRAND` | 否 | `nio` | 登录页默认的品牌：nio（蔚来）、onvo（乐道）或 firefly（萤火虫）；登录时可以改选。 | crates/nio-mated/src/lib.rs |
| `NIO_FETCH_ENABLED` | 否 | `1` | 设为 0 时不启动任何定时任务，仅响应手动触发。 | crates/nio-mated/src/lib.rs |
| `NIO_APP_VERSION` | 否 | — | 桌面端显示的应用版本。 | crates/nio-mated/src/change.rs |
| `NIO_DESKTOP_DATA_DIR` | 否 | — | 覆盖桌面端数据目录，用于开发和测试。 | src-tauri/src/main.rs |
| `NIO_APP_ID` | 否 | `local.niomate.app` | 打包 Mac 应用时用的编号，换一个可以和已安装的应用同时存在，只用于测试。 | scripts/bundle-tauri-app.mjs |
| `NIO_DESKTOP_RESOURCES` | 否 | — | 覆盖桌面端资源目录，用于开发和测试。 | src-tauri/src/supervisor.rs |
| `NIO_DESKTOP_SMOKE` | 否 | — | 桌面端冒烟测试开关。 | src-tauri/src/commands.rs<br>src-tauri/src/main.rs |
| `NIO_DESKTOP_SMOKE_REFRESH` | 否 | — | 桌面端冒烟测试时额外触发一次刷新。 | src-tauri/src/main.rs |
| `NIO_LEGACY_USER_DATA` | 否 | — | 覆盖旧版数据目录位置，用于迁移测试。 | src-tauri/src/migration.rs |
| `NIO_MATED_BIN` | 否 | — | 覆盖桌面端启动的后台服务，默认是应用自己。 | src-tauri/src/supervisor.rs |
| `NIO_STOCK_WATCH_API_URL` | 否 | — | 覆盖库存接口地址，用于测试。 | crates/nio-mated/src/stock_watch.rs |
| `NIO_WELFARE_GATEWAY_ORIGIN` | 否 | — | 覆盖福利网关地址，用于测试。 | crates/nio-mated/src/welfare.rs |
| `NIO_DESKTOP_FINGERPRINT_SOCKET` | 否 | — | 仅桌面壳设置：nio-mated 通过该套接字请求盲盒指纹。 | crates/nio-mated/src/welfare.rs<br>src-tauri/src/supervisor.rs |
| `NIO_ANDROID_SIGNING` | 否 | — | 仅维护者打安卓安装包时使用，服务不读取。指向仓库外的 android.properties，里面是密钥文件名、别名和密码；缺省为 ~/.nio-mate-signing/android.properties。直接用 Gradle 构建时不设置，就用本机的调试密钥。 | apps/android/build.gradle.kts<br>scripts/bundle-android.mjs |

### 3.6 侧功能扩展

| 变量 | 敏感 | 默认 | 说明 | 读取位置 |
| --- | --- | --- | --- | --- |
| `NIO_ALERT_LOW_SOC` | 否 | `20` | 最小值 0；低电量提醒阈值（%）；0 关闭低电量提醒；负数或非数值回退 20。充电中（charge_state === 1）不提醒。 | crates/nio-mated/src/vehicle_alerts.rs |
| `NIO_ALERT_COOLDOWN_MIN` | 否 | `360` | 必须 > 0 的有限数字（无整数下限，如 0.5 合法）；<=0 或非数值回退 360。 | crates/nio-mated/src/vehicle_alerts.rs |
| `NIO_ALERT_OFF` | 否 | （空） | 逗号分隔的提醒类型，列出的不再提醒：low_battery、unlocked、charge_complete、tyre、warning（车辆报警）、guard（守卫模式告警）、parked（车停了很久）、low_voltage（低压电瓶偏低）、insurance（保险快到期）、place、milestone、streak（NOP+ 打卡快要中断）、free_swap（长途中提醒免费换电还剩几次）、stock、rewards（签到与福利结果）、monthly（每月用车月报）、update（NIO Mate 新版本，关闭后也不再每天查询）、backup（自动备份连续一天没有成功）。登录失效始终提醒。 | crates/nio-mated/src/alert_rules.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_ALERT_QUIET` | 否 | （空） | 免打扰时段 HH:MM-HH:MM（北京时间，可跨零点），格式不对时视为没有。时段内不判断提醒，结束后情况还在才提醒；签到与福利结果等到结束再推送；登录失效不受影响。 | crates/nio-mated/src/alert_rules.rs<br>crates/nio-mated/src/workspace.rs<br>src/lib/env-config.ts |
| `NIO_LANG` | 否 | `zh` | 提醒、推送、月报和 MQTT 实体名用什么语言：`zh` 或 `en`，其他值按 `zh`。Mac 应用没有设置时跟随系统，Docker 版默认 `zh`。界面语言在每台设备上自己选，不受它影响。 | crates/nio-mated/src/alert_rules.rs<br>crates/nio-mated/src/workspace.rs<br>src-tauri/src/supervisor.rs<br>src/components/AlertSettingsPanel.tsx<br>src/lib/env-config.ts |
| `NIO_TELEGRAM_BOT_TOKEN` | 是 | （空） | Telegram 机器人的 Token，格式为“数字:字母”；和 NIO_TELEGRAM_CHAT_ID 都填写后，推送同时发到 Telegram。 | crates/nio-mated/src/push.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/AlertSettingsPanel.tsx<br>src/lib/env-config.ts |
| `NIO_TELEGRAM_CHAT_ID` | 否 | （空） | 接收推送的聊天 ID；个人为正数，群组为负数，公开频道可用 @名称。 | crates/nio-mated/src/push.rs<br>crates/nio-mated/src/workspace.rs<br>src/components/AlertSettingsPanel.tsx<br>src/lib/env-config.ts |
| `NIO_TELEGRAM_API_ORIGIN` | 否 | `https://api.telegram.org` | Telegram Bot API 的地址；访问不了官方地址时，可以填自己的反向代理，例如 https://tg.example.com。只能在 config.env 或环境变量里设置。 | crates/nio-mated/src/push.rs |
| `NIO_STOCK_WATCH_URL` | 是 | — | 仅覆盖「换电券」监控商品链接；驾享券始终用内置链接。 | crates/nio-mated/src/stock_watch.rs |
| `NIO_STOCK_WATCH_POLL_SEC` | 否 | `300` | 最小值 60；库存检查间隔；parseInt 后 max(60, n)，非数值回退 300；可通过 PUT /api/stock-watch/poll-sec 写回 env 文件。 | crates/nio-mated/src/fetch.rs<br>crates/nio-mated/src/stock_watch.rs |
| `NIO_STOCK_WATCH_COOKIE` | 是 | （空） | goodsDetail 请求整段 Cookie；组装请求时先移除已有 SZCRtoken= 再附加 Token。 | crates/nio-mated/src/fetch.rs<br>crates/nio-mated/src/stock_watch.rs |
| `NIO_STOCK_WATCH_TOKEN` | 是 | （空） | 写入 Cookie 的 SZCRtoken 值，同时作为 token 请求头发送。 | crates/nio-mated/src/stock_watch.rs |
| `NIO_CHECKIN_USER_AGENT` | 否 | — | 签到请求 UA；缺省回退 NIO_VEHICLE_USER_AGENT（已注册但未自定义时用签到内置 UA），不回退 NIO_USER_AGENT。 | crates/nio-mated/src/checkin.rs |
| `NIO_CHECKIN_API_HEADERS` | 是 | — | JSON 对象合并到签到请求头；非法 JSON 抛「不是合法 JSON」。 | crates/nio-mated/src/checkin.rs |
| `NIO_MYSTERY_BOX_PAGE_URL` | 是 | `https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page` | 盲盒指纹页面覆盖；未设置时用 LOTTERY_PAGE（自动附加 is_nav_show=false 与 wv=lg）。 | crates/nio-mated/src/welfare.rs |

## 4. 兼容旧名称

主变量缺失时使用：

| 旧名称 | 主变量 | 读取位置 |
| --- | --- | --- |
| `NIO_ACCESS_TOKEN` | `NIO_VEHICLE_ACCESS_TOKEN` | crates/nio-mated/src/change.rs<br>crates/nio-mated/src/checkin.rs |
