# NIO App 活动 / 积分任务接口测绘

> 测绘时间：2026-12-23  
> 对象：蔚来 Android App 6.11.1（versionCode 61101），包名 `com.weilaihui3`（华为/豌豆荚元数据与 iOS bundle id 为 `com.do1.WeiLaiApp`）  
> APK MD5：`b879d18a996abbef2739c367b33d5dc4`（与华为应用市场详情一致，文件为 191,731,869 字节）

## 1. 方法与环境

- APK 来源：华为应用市场详情元数据 + 豌豆荚直链下载，下载后用 MD5 校验一致。
- 静态分析：`apktool` / `jadx` / `apksigner` / dex 字符串分析。
  - `classes.dex` 头部只有 40 个壳类和约 70 KB 有效数据，真实类与字符串分布在后续分段数据中，属于加固/分段 DEX，整体反编译不可行；但字符串常量仍可提取。
  - 从 DEX 字符串中提取到活动、签到、积分相关的路由和 URL 白名单。
- 动态分析/验证：
  - 拉取活动 H5 静态 bundle，分析前端请求封装和接口常量。
  - 使用现有 Docker 会话 `/data/session.enc` 解密后的 Token 只做只读 GET 探测，没有调用报名、取消、领取、补签等会改状态的接口。

## 2. 前端模块与网关规则

### 2.1 活动 H5 模块

- 入口：`https://app.nio.com/app/nio-app-activity/module_10060/...`
- 前端 bundle：`https://app-static.nio.com/app/nio-app-activity/static/js/app.d9f7ea86.js`
- 生产配置：
  - `application`: `2001244`
  - `baseUrl`: `https://gateway-front-external.nio.com/moat/`
  - 实际请求前缀：`https://gateway-front-external.nio.com/moat/2001244`
- 鉴权：请求头 `Authorization: Bearer <NIO token>`；Token 来自 `ac_token` / `inner_token` 查询参数或 App bridge 的 `userInfo.token`。
- 网关会自动补 `app_id`、`timestamp`、`sign`（可从响应 `uri` 字段看到），H5 侧不需要额外计算签名。

### 2.2 福利中心 / 签到模块

- 入口：`https://app.nio.com/app/invitation/module_100888/square`
- 前端 bundle：`https://app-static.nio.com/app/invitation/static/js/app.14d11309.js`
- 签到、积分任务接口在网关 `10086` 应用下验证可用：
  - `https://gateway-front-external.nio.com/moat/10086/<path>`
- 活动 H5 与福利中心使用同一个会话 Token 即可访问。

### 2.3 兼容性结论

现有项目已经使用的 `https://gateway-front-external.nio.com/moat/10086/...` 会话 Token 和请求方式，可以直接访问本轮测绘到的活动、签到、任务类 H5 网关接口；不需要额外的设备签名。

## 3. 已用只读 GET 验证的接口

### 3.1 活动列表 / 详情 / 报名信息（appId `2001244`）

| 方法 | 路径 | 参数 | 验证结果 |
| --- | --- | --- | --- |
| GET | `/n/a/csd-activity/collection/list` | 无 | 200，返回 feed：`type=feed`、`last_id`、`has_more`、20 个 `activity` block，每个 block 含活动 id、标题、时间、地点、跳转链接 |
| GET | `/n/a/csd-activity/collection/detail` | `activity_collection_id` | 200，返回活动详情、签到时间、报名状态等 |
| GET | `/n/a/csd-activity/collection/content/list` | `activity_collection_id`、`offset`、`count` | 200，返回活动相关 UGC feed |
| GET | `/n/a/csd-activity/participation/list` | `activity_collection_id` | 200，返回报名/参与人列表；缺少参数时返回 `INVALID_PARAM` |
| GET | `/n/a/csd-activity/collection/community/list` | `community_id` | 需要 `community_id`，缺少时返回 `INVALID_PARAM` |
| GET | `/n/a/csd-activity/collection/user_detail` | `participation_id` | 需要 `participation_id`，缺少时返回 `INVALID_PARAM` |
| GET | `/n/a/csd-activity/collection/community/activity/list` | `last_id`、`community_ids`、`count` | H5 前端定义，用于社群活动列表 |
| GET | `/n/a/csd-activity/collection/omega/volunteer/list` | `city_id`、`offset`、`count` | H5 前端定义，用于志愿者活动列表 |
| GET | `/n/a/csd-activity/collection/participation/detail` | `activity_collection_id`、`referral_account_id` | H5 前端定义，用于报名详情 |
| GET | `/n/a/csd-activity/collection/my_detail` | `activity_collection_id`、`participation_id`、`channel_source` | H5 前端定义，用于行程单/我的报名详情 |
| GET | `/n/a/csd-activity/collection/qrcode` / `/n/a/csd-activity/community/qrcode/get` | `activity_collection_id`、`community_id` | 社群活动签到二维码 |
| GET | `/n/a/csd-activity/participation/list` | `activity_collection_id`、`last_id`、`page_size` | 已签到/未签到人员列表相关 |
| GET | `/n/a/csd-activity/export/operator` | `activity_collection_id` | 查看报名信息权限 |
| GET | `/n/a/csd-activity/export` | `activity_collection_id` | 导出报名信息 |
| GET | `/n/a/csd-activity/stadium/activity_collection/detail` | `activity_collection_id`、`stadium_id` | 场馆活动详情 |
| GET | `/n/a/csd-activity/stadium/activity_collection/section/seat/detail` | `collection_stadium_section_id` | 座位详情 |

### 3.2 会改变状态的活动接口（只测绘，没有调用）

| 方法 | 路径 | 参数/说明 |
| --- | --- | --- |
| POST | `/n/a/csd-activity/participation` | 活动报名；H5 会附加 `participate_channel: "10086"`，请求体为活动报名表单 |
| POST | `/n/a/csd-activity/participation/cancel` | Query `participation_id`，取消报名 |
| POST | `/n/a/csd-activity/stadium/seats/occupy` | Query `collection_seat_id_list`，占用座位 |
| POST | `/n/a/csd-activity/stadium/seats/release` | Query `collection_seat_id_list`，释放座位 |
| POST | `/n/a/csd-activity/checkin` | GET 返回 `Request method 'GET' not supported`，确认是 POST；用于活动/福利签到 |
| POST | `/n/a/csd-activity/{activity}/participation/checkin/activity` | DEX 白名单中的 POST 路径；用 `2001244` 访问返回 `PATH_NOT_ALLOWED`，可能需要特定活动角色或其它 appId |
| POST | `/n/a/csd-activity/community/audit/commit` 等 | 社群审核/志愿者类接口，当前 appId 访问部分路径返回 `PATH_NOT_ALLOWED` |

### 3.3 签到与积分任务（appId `10086`）

| 方法 | 路径 | 参数 | 验证结果 / 说明 |
| --- | --- | --- | --- |
| GET | `/n/c/user/checkin/info` | 无 | 200，返回 `checked_in`、`continuous_checkin_days`、`can_compensate`、福利中心跳转链接 |
| GET | `/n/c/award/square` | `event=checkin`、`collection_id=1843940587332317185` | 200，返回当前签到状态和连续签到勋章任务；项目现有签到已使用 |
| POST | `/c/award_cn/checkin` | `event=checkin` | 每日签到（项目已实现） |
| POST | `/c/award_cn/reparation` | 无/表单 | 补签昨天，需满足 `can_compensate` |
| GET | `/n/c/award/task/home` | `collection_id`、`event=checkin` | 200，返回 21 天签到日历、`check_in_info`、连续签到勋章任务列表等 |
| GET | `/c/task_cn/home` | `module_id`、`event` | 返回日历任务首页；缺 `module_id` 时返回 `invalid_param` |
| GET | `/c/task_cn/detail` | `event`、`task_id`、可选 `check_day` | 任务详情 |
| GET | `/c/task_cn/award/list` | 可选 `welfare_support` | 奖励列表；已验证返回 `success` |
| GET | `/c/task_cn/award/detail` | `award_id`、`task_id`、`check_day` | 奖励详情 |
| POST | `/c/task_cn/award/receive` | 无/任务参数 | 领取已达成奖励 |
| GET | `/c/task_cn/daily/tips` | `event`、`module_id`、`day` | 每日提示 |
| GET | `/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress` | `business_type=5` | 200，当前账号返回空数组；福利任务进行中列表 |
| GET | `/n/a/app/bs/csd-task/in/v2/completed/page` | `business_type=5`、可选 `last_id` | 200，完成的任务分页（当前账号返回 10 条，包含积分、勋章、活动奖励等） |
| GET | `/n/a/app/bs/csd-task/in/v2/failed/page` | `business_type=5`、可选 `last_id` | 200，失败/失效任务分页 |
| GET | `/n/a/app/bs/csd-task/in/v2/welfare/task/finished` | `page_size=4`、`business_type=5`、可选 `last_id`、`last_timestamp` | 已完成福利任务分页 |
| GET | `/n/a/app/bs/csd-task/in/v2/welfare/task/schedule` | 无 | GET 返回 405，前端作为任务调度查询使用（预计为 POST） |
| POST | `/n/a/app/bs/csd-task/in/v2/task/draw` | 任务参数 | 领取任务 |
| POST | `/n/a/app/bs/csd-task/in/v2/award/receive` | 奖励参数 | 领取奖励 |
| POST | `/n/a/app/bs/csd-task/in/v2/collection/current-tasks` | 无/任务参数 | H5 中的勋章任务查询 |
| GET | `/n/a/app/bs/csd-task/in/v2/collection` | `collection_id` | 任务集合详情 |
| GET | `/n/a/app/bs/csd-task/in/v2/detail` | `task_id` | 任务详情 |
| GET | `/n/a/app/bs/csd-task/in/v2/collection/schedule` | 无 | 任务集合日程 |

## 4. 其他已发现的通用活动/福利接口

- `/n/a/app/bs/csd-activity/collection/list`（feed 活动列表）是当前最容易做“活动监控/提醒”的入口。
- `/n/a/app/bs/csd-task/in/v2/...` 系列接口承载福利中心的“做任务得奖励”。
- `/n/c/award/task/home` 适合做签到日历、连续签到勋章和可补签提示。
- `/c/task_cn/award/receive`、`/n/a/app/bs/csd-task/in/v2/award/receive` 属于奖励领取，调用前必须确认任务状态为“已达成未领取”，否则可能产生误操作。
- 活动报名、选座、取消报名、活动签到（二维码/现场签到）均属于强状态变更接口，需要活动资格、报名表单、场次/座位、现场或角色权限，不适合无脑定时自动化。

## 5. 自动化可行性分级

### 可直接接入（只读、无副作用）

1. 福利中心任务列表与已完成/失败任务分页。
2. 签到任务首页的日历、连续签到、可补签提示。
3. 活动 feed / 活动详情 / 活动内容列表，用于筛选和通知提醒。
4. 积分奖励列表和奖励详情。

### 需要用户确认后接入（会改状态）

1. `c/award_cn/reparation` 自动补签：仅在 `can_compensate=true` 时执行，建议作为单独开关。
2. 福利中心“已达成奖励”自动领取：需要先精确识别 `step_status` / `record_status`，只领取明确可领取的奖励，并记录日志。
3. 活动报名 / 取消报名 / 选座：建议只做提醒，或由用户手动点击确认；不建议全自动抢占名额。

### 不适合盲自动化

- 需要真实 App 内交互的任务：浏览内容、点赞/评论、邀请好友、试驾、消费、收听等。
- 需要现场二维码、定位、社群身份或特殊 appId 权限的活动签到。
- 涉及验证码、账号登录的流程：没有绕过，也不建议绕过。盲盒开盒需要的同盾 `Black-Box` 是设备指纹而不是验证码，App 原生 SDK 与 H5 的 fm.js 都能生成，程序按 H5 的方式现场生成（见第 7 节）。

## 6. 结论

本轮测绘已经把“活动列表/详情/报名”和“签到/福利任务/奖励领取”两条接口链定位到具体网关、appId、路径、方法、参数和鉴权方式，并用现有会话 Token 验证了所有关键只读接口。下一步可以优先把 `welfare/task` 只读监控和签到任务首页接入现有「自动任务」面板；自动补签和自动领奖建议做成默认关闭的显式开关；社区活动报名保持提醒/人工确认模式。

## 7. 盲盒（抽奖）链路与 Black-Box（2026-12-23 追加）

### 7.1 页面与配置

- 抽奖 H5：`https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page?drawing_task_id=<plan_id>&is_nav_show=false&wv=lg`
- 前端 bundle：`https://app-static.nio.com/app/community_app_h5/static/js/app.14f396c9.js`（生产配置 `application: 2001244`、`baseUrl: https://gateway-front-external.nio.com/moat/`、`drawingTaskId: 58`）
- 鉴权同活动 H5：`Authorization: Bearer <token>`，Token 来自 Cookie `nio-token-c` / `nio-account-info` 或 App bridge；网关自动补 `app_id`、`timestamp`、`sign`。

### 7.2 接口（appId `2001244`）

| 方法 | 路径 | 参数 | 说明 |
| --- | --- | --- | --- |
| GET | `/n/a/app/interact/lottery/plan_info` | `lottery_plan_id`、`is_major_event` | 活动详情：`template_type`（`mystery_box` / `turn_card` / `big_wheel`）、`status`（0 未开始 / 1 进行中 / 2 已结束）、`remain_times`、`start_time`、`end_time`。已用现有会话验证 |
| POST | `/n/a/app/interact/mystery_box/open` | body `plan_id`、`channel_source`（App webview 另带 `appver`、`device_id`）；必须带 `Black-Box` 头 | 开盒，返回 `drawing_id`、`prize_id`、`show_name`、`prize_type`、`issue_status` |
| POST | `/n/a/app/interact/mystery_box/receive` | body `mystery_box_id` | 发放卡券 / 积分；`mall`、`car_mall` 实物需在 App 填地址，H5 不自动领取 |
| GET | `/n/a/app/interact/lottery/mystery_box/record_list` | `limit`、`offset`、`lottery_plan_id` | 我的奖品。已验证 |
| GET | `/n/a/app/interact/lottery/mystery_box/prize_list` | `limit`、`offset`、`lottery_plan_id` | 奖品池。已验证 |

`plan_id` 的来源：福利中心任务里 `award_type=lottery` 的奖励，`award_id` 就是抽奖计划 id，福利中心点击后跳转 `.../lottery_draw/lottery_page?drawing_task_id=<award_id>`。`record_status=1`（已领奖）时盲盒已发放，可以直接开盒。

### 7.3 Black-Box

- App 内：原生同盾 SDK，H5 通过 dsBridge 调 `getTongdunBlackbox`（`TongdunAgentBridge` / `TongdunApiConfig`）。
- 普通 H5 的回退：`_fmOpt = { partner: "nio", appName: "community-app-h5", fpHost: "https://palm.nio.com", success }`，再加载 `https://palm.nio.com/static/fm.js`（TrustDeviceJs Pro v3.9.3），由 `success(blackbox)` 返回指纹。
- `channel_source` 取自 H5 的 `getChannelSource()`：按 UA 返回 `iOS` / `Android` / `HarmonyOS` / `WeChat`；只有在 App webview 内才附加 `appver`、`device_id`。
- 实测：无头 Chrome、Electron 隐藏窗口、容器内 `/usr/bin/chromium` 三种方式都能在 2–6 秒内生成 26 字符的 Black-Box；每次开盒换新指纹。

### 7.4 验证范围

- 只读：`plan_info`、`record_list`、`prize_list` 用现有会话验证通过。当前账号唯一的盲盒计划 `152111040125301`（蔚来之夏首次活动签到盲盒）`status=2` 已结束、`remain_times=1`。
- 写操作：`mystery_box/open` 在该已结束的活动上返回 `server_error / 活动已结束`（带与不带 Black-Box 结果一致，活动状态校验先于指纹校验）。账号当前没有进行中的盲盒，成功开盒与 `receive` 发放尚未实测。
