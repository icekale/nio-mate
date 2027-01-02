# 外部 API 与通知契约

> 基线：`main @ 64537d9`（Phase 1 契约冻结）。来源实现：scripts/nio-desktop-api.ts、scripts/nio-widget.ts、scripts/nio-api.ts、scripts/nio-login.ts、scripts/nio-change.ts、scripts/nio-checkin.ts、scripts/nio-activity.ts、scripts/nio-welfare.ts、scripts/nio-mystery-box.ts、scripts/nio-radio.ts、scripts/amap-geocode.ts、scripts/stock-watch.ts、scripts/mystery-box-blackbox.ts、scripts/notify.ts、scripts/vehicle-alerts.ts、scripts/fetch-log-detail.ts、src/lib/nio-api-errors.ts。
> 签名黄金向量：scripts/nio-signing.test.ts。通知夹具：fixtures/external/notifications.json；对应测试：scripts/external-contract.test.ts。

## 1. 公共约定

- 蔚来网关域名为 `https://gateway-front-external.nio.com`，路径以 `/moat/<app_id>/...` 区分应用：`1100518` 登录、`10086` 福利/签到/广播/活动、`2001244` 盲盒与活动列表、`2001248` 群盲盒、`1100367` 售后/服务订单。
- 成功的 `result_code` / `resultCode` 通常为 `"success"` 或 `"0000"`；不同接口对可接受值略有差异，后文按功能标注。
- 桌面已登录账号时，`activeSession()` 存在。scripts/http-headers.ts#fetchWithAsciiHeaders 会把请求转交 scripts/nio-desktop-api.ts#fetchWithSession，由后者注入 `Authorization: Bearer <token>`、移除 `Cookie`/`Host` 并按白名单校验目标 URL；因此侧功能请求同样受第 2 节白名单约束。无会话时使用 `config.env` 中的 Token / Cookie 头直接请求。
- 侧功能请求普遍使用 `redirect: "error"` 与 `AbortSignal.timeout(15_000)`；桌面会话请求超时 20 秒（`20_000`）。

## 2. 桌面账号请求：白名单、签名与身份头

实现：scripts/nio-desktop-api.ts#fetchWithSession。`NioSession.request` 负责在 `NioAuthError` 时续期并重试一次；每次重试都使用当前 Token 重新构造请求与签名。

### 2.1 允许的目标

- 仅允许满足以下之一且不含 `url.username` / `url.password` 的 URL；其余抛出 `该地址不支持蔚来账号授权`：
  1. **车辆 GET**（`method === "GET"` 且 `vehicleRoute(url)` 为真）：`https://app.nio.com` 的 `/app/api/icar/v2/switch/cars`、`/app/api/icar/v2/widget/info`；`https://icar.nio.com` 的 `/api/2/rvs/vehicle/<[\w-]+>/status`、`/api/1/vehicle/journey_merge/status`、`/api/1/vehicle/journeys/daily_data`。
  2. **网关白名单**（`url.origin === "https://gateway-front-external.nio.com"` 且方法匹配 `gatewayRoutes`）。查找前把 `url.pathname` 中连续 `/` 折叠为单个 `/`（`replace(/\/{2,}/g, "/")`），实际请求 URL 不重写。

另外允许读取车辆行程和月报的 3 个 GET（路径含车辆编号，见 3.7.4），以及维保订单和费用明细的 2 个 GET（路径含订单号，蔚来、乐道和萤火虫各一个网关编号，见 3.7.6）。

`gatewayRoutes`（共 47 条，精确路径 + 方法）：

| 方法 | 路径 |
|---|---|
| GET | `/moat/10086/n/c/award/square` |
| GET | `/moat/10086/n/c/award/task/home` |
| GET | `/moat/10086/n/c/user/checkin/info` |
| GET | `/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress` |
| GET | `/moat/10086/n/a/app/bs/csd-task/in/v2/completed/page` |
| GET | `/moat/10086/n/a/app/bs/csd-task/in/v2/failed/page` |
| GET | `/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/finished` |
| GET | `/moat/10086/n/a/app/bs/csd-task/in/v2/page` |
| GET | `/moat/10086/n/a/app/bs/csd-task/in/v2/detail` |
| GET | `/moat/10086/n/c/csd-config/config` |
| GET | `/moat/10086/n/a/csd-activity/collection/my_detail` |
| GET | `/moat/10086/n/a/csd-activity/collection/participation/detail` |
| GET | `/moat/10086/n/a/csd/reward/config` |
| GET | `/moat/10086/n/a/csd_community/h5/community/joined` |
| GET, POST | `/moat/10086/c/award_cn/checkin` |
| GET | `/moat/10086/c/task_cn/home` |
| POST | `/moat/10086/c/award_cn/reparation` |
| POST | `/moat/10086/c/task_cn/award/receive` |
| POST | `/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive` |
| POST | `/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw` |
| POST | `/moat/10086/n/c/app/event/sync` |
| POST | `/moat/10086/n/a/csd-activity/checkin` |
| GET | `/moat/2001244/n/a/csd-activity/collection/list` |
| GET | `/moat/2001244/n/a/app/interact/lottery/plan_info` |
| GET | `/moat/2001244/n/a/app/interact/lottery/mystery_box/record_list` |
| POST | `/moat/2001244/n/a/app/interact/mystery_box/open` |
| POST | `/moat/2001244/n/a/app/interact/mystery_box/receive` |
| GET | `/moat/2001244/app/api/mercury/v1/landing-page/boxes` |
| GET | `/moat/2001244/app/bs/mix/in/user/homepage/posts` |
| POST | `/moat/2001244/app/api/mercury/v1/landing-page/open-box` |
| POST | `/moat/2001244/app/api/mercury/v1/landing-page/open-box/batch` |
| POST | `/moat/2001248/v1/in/group-mystery-box/receive` |
| POST | `/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder` |
| POST | `/moat/2000158/v1/app/bill/list` |
| POST | `/moat/2000158/v1/app/bill/detail` |
| POST | `/moat/1100367/api/v1/otd/car/consumer/order/service/v3/init` |
| GET | `/moat/1100461/api/1/vehicle/tele/achievement` |
| GET | `/moat/1100461/api/1/vehicle/tele/achievement/detail` |
| GET | `/moat/1100461/api/2/rvs/vehicle/smart_driving_mileage/query_statistic` |
| GET | `/moat/1100461/api/2/rvs/vehicle/smart_driving_mileage/query_last_range` |
| GET | `/onvo/moat/2001251/n/a/csd-task/v2/in_progress/page` |
| GET | `/onvo/moat/2001251/n/a/csd-task/v2/finished/page` |
| GET | `/onvo/moat/2001251/n/a/gameplay/v1/moc/arrange/detail` |
| POST | `/onvo/moat/2001251/n/a/csd-task/v2/award/receive` |
| POST | `/onvo/moat/2001251/n/a/app/interact/mystery_box/open` |
| POST | `/onvo/moat/2001251/n/a/app/interact/mystery_box/receive` |
| POST | `/onvo/moat/2001251/n/a/gameplay/v1/moc/daily_onvo/mystery_box/expose` |

注意：侧功能脚本还有未列入 `gatewayRoutes` 的路径，例如活动详情 `/moat/10086/n/a/csd-activity/collection/detail`（scripts/nio-activity.ts#fetchActivityRegistration 使用）；桌面有会话时经 `fetchWithSession` 会被拒绝，无会话直接请求不受此白名单约束。登录网关 `/moat/1100518/...` 也不在 `gatewayRoutes` 中，走独立请求。

### 2.2 请求头

- 所有 `fetchWithSession` 请求：`headers.delete("cookie")`、`headers.delete("host")`、`Authorization: Bearer <login.token>`，`redirect: "error"`，20 秒超时。
- 车辆 GET 追加：`Accept: application/json,text/json,text/plain`、`Accept-Language: zh-CN,zh-Hans;q=0.9`、`User-Agent: VehicleWidgetExtension/6.9.0 (com.do1.WeiLaiApp.NIOVehicleWidget; build:2672) Alamofire/5.9.1`（常量 `APP_VERSION = "6.9.0"`）。路径以 `/status` 结尾时（当前为 RVS 车况）追加 `widget_family: accessoryCircular`、`widget_identifier: widget.small.watch.nio.guardian`。
- 网关请求只注入 `Authorization`，不追加车辆专用头。

### 2.3 signedVehicleGet（车辆 GET 签名）

`signedVehicleGet(input, { token, deviceId }, now = Date.now())` 返回带 `sign` 的 `URL`：

1. 删除已有 `sign`；强制设置 `app_id=10002`、`app_ver=6.9.0`、`device_id=<login.deviceId>`、`region=cn`、`lang=zh-CN`、`timestamp=<floor(now/1000)>`（会覆盖输入 URL 中同名参数）。保留重复参数（如多个 `field`）。
2. 取全部 query 参数，按 key 字典序、key 相同按 value 字典序排序；以解码后的 `key=value` 用 `&` 拼接为 canonical（URLSearchParams 迭代值，不重新编码）。
3. `material = "GET" + url.pathname + "?" + canonical + "2bc9b00fdcf8f7ded6d77afdd7077e79" + "Bearer " + token`（固定盐 `2bc9b00fdcf8f7ded6d77afdd7077e79`）。
4. `sign = md5(material)` 的 32 位小写 hex，写回 `sign` 参数；最终 URL 由 `URLSearchParams` 编码（空格为 `+`，中文/加号按标准 query 转义）。

scripts/nio-signing.test.ts 中的黄金向量：

- 输入 `https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?field=soc&field=door&field=soc&b=2&a=1&sign=stale&app_id=99999&region=us`，token `token-alpha-123`，deviceId `device-alpha`，`now = 1_700_000_000_123` -> `sign=f4d7e1d1bf718777cc4bef590ccc0bfd`；`timestamp=1700000000`、`app_id=10002`、`region=cn`、`app_ver=6.9.0`，三个 `field` 保留原顺序。
- 输入 `https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?q=hello%20world&city=%E4%B8%8A%E6%B5%B7&plus=a%2Bb&field=soc`，token `token-beta-456`，deviceId `device-beta`，`now = 1_712_345_678_999` -> `sign=435b22f71dfae1c9e89807abfb15426d`、`timestamp=1712345678`；签名使用解码值（`hello world`、`上海`、`a+b`），返回 query 含 `q=hello+world`、`city=%E4%B8%8A%E6%B5%B7`、`plus=a%2Bb`。

### 2.4 widget 签名（独立环境变量模式）

scripts/nio-widget.ts 用于未登录会话的 Postman 风格 widget 请求（`loadFetchConfig` 在无会话且 `NIO_VEHICLE_API_MODE=widget` 或提供 `NIO_VEHICLE_ID` + `NIO_VEHICLE_DEVICE_ID` 时启用）：

- 参数默认值（`widgetParamsFromEnv`，`NIO_VEHICLE_<NAME>` 优先，其次 `NIO_<NAME>`）：`region=cn`、`app_id=10002`、`timestamp=<seconds>`、`lang=zh-CN`、`vehicle_id`（必填）、`app_ver=6.5.3`、`device_id`（必填）、`widget_functions=rvs_run_frequent_appointment,rvs_set_defender_mode,rvs_rpa_out,rvs_exe_findme`、`widget_size=medium`。
- canonical：对 `region, app_id, timestamp, lang, vehicle_id, app_ver, device_id, widget_functions, widget_size` 按 key 字典序拼接 `k=v&...`（不含 `sign`）。
- `computeWidgetSign(params, secret, algo = "md5_append")`：
  - `md5_append`（默认，未知算法也回退到此）：`md5(base + secret)`
  - `md5_prepend`：`md5(secret + base)`
  - `md5_append_key`：`md5(base + "&key=" + secret)`
- `buildWidgetUrl()` 优先级：`NIO_VEHICLE_API_SIGN`/`NIO_API_SIGN` 与 `NIO_VEHICLE_API_TIMESTAMP`/`NIO_API_TIMESTAMP` 同时存在 -> 直接使用；否则 `NIO_VEHICLE_SIGN_SECRET`/`NIO_SIGN_SECRET` -> 按 `NIO_VEHICLE_SIGN_ALGO`/`NIO_SIGN_ALGO`（默认 `md5_append`）计算；否则仅有固定 sign -> 使用；都没有则抛错。请求头由 `widgetHeadersFromEnv()` 生成，支持 `NIO_VEHICLE_API_HEADERS`/`NIO_API_HEADERS`、`NIO_VEHICLE_ACCESS_TOKEN`/`NIO_ACCESS_TOKEN` 等别名，并对头值做 ASCII 校验。
- 黄金向量（`WIDGET_PARAMS`：`region=cn, app_id=10002, timestamp=1700000000, lang=zh-CN, vehicle_id=VIN123, app_ver=6.5.3, device_id=device-abc, widget_functions=rvs_set_doorlock,rvs_exe_findme, widget_size=medium`；secret `widget-secret`）：`md5_append` -> `6c28a684ae510118126bf17127557208`；`md5_prepend` -> `a4a5c47b603976ba6627be85050c454f`；`md5_append_key` -> `d5f7643d3d5ce107c0867173b8668298`。
- 注意：桌面有会话时，`widget/info` 也走 `fetchWithSession` -> `signedVehicleGet`（`app_ver=6.9.0`），不使用 `computeWidgetSign`。

### 2.5 结束码与错误分类

`fetchWithSession` 读取克隆响应 JSON（失败为 `null`），取 `code = String(payload?.result_code ?? payload?.resultCode ?? "")`。若 `code` 匹配 `/^[a-z][a-z0-9_]{0,48}$|^\d{1,6}$/i`，错误信息附带 ` · <code>`；`reason = "HTTP <status> · <code>"`。判定顺序：

1. `code.toLowerCase().includes("sign")` -> `NioSignError("蔚来拒绝了请求签名（<reason>）")`。
2. 过期码 `/^(?:token_expired|expired_token|access_token_expired)$/i`；拒绝码 `/^(?:invalid_token|token_invalid|unauthorized|not_login|auth_failed|invalid_access_token|0002)$/i`，或 HTTP 401。
3. 路径为 RVS（`/api/2/rvs/vehicle/` 前缀）或 widget（`/widget/info` 后缀）且未命中过期码，同时命中拒绝码或 HTTP 403 -> `VehicleAccessError`（`实时车况未获授权（...）` / `小组件车况未获授权（...）`）。RVS/Widget 会用 HTTP 200 表示未授权，故不能只看状态码。
4. 命中过期码、拒绝码，或 `payload?.resultMsg === "用户名不能为空"` -> `NioAuthError("蔚来会话失效（<reason>）")`。
5. 其余返回原始 `Response`，由调用方检查 `res.ok` 与结果码。

src/lib/nio-api-errors.ts 的错误类与映射：

- `NioErrorKind = "sign" | "auth" | "generic"`；`NioApiError(message, kind = "generic")`（`name = "NioApiError"`）；`NioSignError`（`kind = "sign"`、`name = "NioSignError"`）；`NioAuthError`（`kind = "auth"`）；`VehicleAccessError extends NioApiError`，默认 `generic`。
- `extractErrorKind(err)`：仅 `err instanceof NioApiError` 返回 `err.kind`；其余未知值、`null`、字符串一律 `"generic"`（`VehicleAccessError` 也是 `NioApiError`，但其 kind 为 `"generic"`）。
- `errorKindLabel`：`sign -> 签名错误`、`auth -> Token 错误`、其余（含 `null`）`拉取错误`。`errorKindHint`：`sign -> 打开「更新 Token」，选中失效的那条，完整地址贴在上面。`；`auth -> 请在「数据同步」重新登录或更新 Token。`；其余 `null`。
- `classifyVehicleApiFailure(payload, httpStatus)`（车辆手动模式 / 车列表）：取 `code = result_code ?? resultCode`；`desc = display_msg ?? message ?? debug_msg ?? result_desc ?? code`。`code === "sign_failed"` 或 `code` 小写含 `"sign"` -> `NioSignError`；否则 `httpStatus` 为 401/403，或 `code + desc` 小写含 `auth` / `token` / `login` / `unauthor` -> `NioAuthError`；否则 `NioApiError(..., "generic")`。
- `classifyChangeApiFailure(payload, httpStatus)`（服务订单）：取 `resultCode ?? result_code` 与 `resultMsg ?? result_desc ?? debug_msg`。`0000` / `success` 返回 generic 并提示“换电接口不应在此分类”；HTTP 401/403、消息小写含 `auth` / `token` / `login` / `unauthor`，或 `msg` 含 `用户名不能为空` -> `NioAuthError`；否则 generic。

## 3. 外部端点清单

### 3.1 登录网关（crates/nio-mated/src/login.rs）

常量：`LOGIN_APP_ID = "1100518"`、`LOGIN_GATEWAY = https://gateway-front-external.nio.com/moat/1100518`、`LOGIN_ORIGIN = https://www.nio.cn`。公共头：`Accept: application/json, text/plain, */*`、`Accept-Language: zh-CN,zh;q=0.9`、`Origin: https://www.nio.cn`、`Referer: https://www.nio.cn/`、Chrome 131 `User-Agent`，可带 `Black-Box`（同盾指纹，见 3.9）。

| 方法与路径 | 请求 | 说明 |
|---|---|---|
| POST `/n/a/user/access/verification_code?hash_type=sha256` | JSON `{mobile, country_code, classifier:"login", captcha_id?, captcha_ticket?, captcha_type?}` | 发送短信验证码。`mobile` 先去除空格与 `-`；`country_code` 默认 `"86"`；`captcha_type` 默认 `"netease"`。响应 `result_code=success` 表示已发送；`require_captcha` 时 `data.captcha_id` 为验证码组件 ID。超时 20 秒。 |
| POST `/n/a/user/access/h5/login?hash_type=sha256` | JSON `{origin_app_id:"1100518", country_code, mobile, device_id, terminal, verification_code, authentication_type:"mobile_verification_code", classifier:"login"}`，头含 `Black-Box` | 短信登录。响应 `result_code=success` 后经 `extractNioLogin` 提取会话。 |
| GET `/n/a/user/access/encrypt_key?hash_type=sha256` | 无 | 返回 `data.key`（Base64URL DER SPKI RSA 公钥）与 `data.key_id`。 |
| POST `/n/a/user/access/mobile/login?hash_type=sha256` | `application/x-www-form-urlencoded;charset=UTF-8`：`origin_app_id, country_code, mobile, device_id, terminal, password_e, key_id, authentication_type=password`，头含 `Black-Box` | 密码登录。`password_e` 为密码经 pepper + SHA3-256 后做 RSA-OAEP 的 Base64URL 结果。 |

- 密码处理：`PASSWORD_PEPPERS` 为 10 个固定 hex：`2976ae25f6b04f719f351e2fd890fa50`、`ed8abe8d1fc3456a8a1e366151c2a6b7`、`6b10b3f89d1c4bfa8199ff3f74aa2887`、`a76d51834a4f4609a38d1a0f5e3d6465`、`e6be849e07c64511a17b777743021af3`、`3edb5e23e8b34f848af4888feb169e9b`、`c527b8e5816346c6a586e7ea9db27fa5`、`bb719cd4f60d4567a19103187e855b30`、`85c9ff17d6cf46bbbea8e8671d25a944`、`9341dc8b84bb422598a890273a28fe09`。`pepperForPassword` 取 `PASSWORD_PEPPERS[Math.abs(password.charCodeAt(0) % 10)] ?? PASSWORD_PEPPERS[0]`；`hashPassword` 返回 `sha3-256(password + pepper)` 的 hex。RSA-OAEP 使用 label 哈希 SHA3-256（空串）与 MGF1-SHA256，明文为 `hashPassword(password)` 的 UTF-8 字节，输出 Base64URL。
- `extractNioLogin(body, now = Date.now())`：`data = body.data ?? body`；依次检查 `login_info`、`account_login_info`、`account_info`、`user_info`（对象）与 `data` 本身。token 取 `token ?? access_token ?? accessToken`，须匹配与 `parseWebLogin` 相同的 `/^[\w.~+/-]{16,8192}={0,2}$/`。userId 取 `account_id ?? userId ?? user_id ?? accountId`，为空时跨上述候选对象查找同名字段。过期时间：找 `expires_at` / `expire_time` / `expiresAt` / `expires` 的有限正数（`< 1e11` 按秒乘 1000）；否则 `expires_in` 正数 -> `now + expires_in * 1000`；否则 JWT 第 2 段 `exp` 按秒乘 1000。`tokenType` 为字符串时保留。均找不到返回 `null`。
- 错误码中文映射（`loginErrorMessage`）：`frequent_operation` 操作频繁；`vc_sending_upper_limit_reached` 当日上限；`vc_expired` 验证码过期；`vc_validation_failed` 验证码错误；`vc_validation_failed_times` 错误次数过多；`no_registration` 未注册；`require_captcha` 需要安全验证；`password_error` / `password_incorrect` / `mobile_password_error` 手机号或密码不正确；其余使用响应 `display_msg` / `message` 或 `登录失败（<code>）`。移动端校验：`86` 为 `/^1\d{10}$/`，其他区号 `/^\d{5,15}$/`。

### 3.2 车辆车况与车列表（app/icar）

- `CAR_LIST = https://app.nio.com/app/api/icar/v2/switch/cars`（GET，经 `fetchWithSession` 签名与鉴权）。`discoverVehicles` 要求 HTTP 成功、`result_code === "success"`；列表取 `body.data`（数组）或 `body.data.cars`；每项取 `vehicle_profile.vehicle_id || vehicle_id`，必须匹配 `/^[\w-]{1,100}$/` 并去重；名称取 `display_name || auth_display_name || model_type || "蔚来"`；车型从 `[model_type, profile.model_type, model_name, profile.model_name, name]` 拼接后大写匹配 `/E[SCTLP]\s?\d{1,2}(?:\s?TOURING|T)?/`，去空白并把 `TOURING` 写成 `T`；`image` 是按该车颜色和轮圈生成的图片地址，只接受 `https://*.nio.com`，无需登录即可下载。
- `vehicleUrl(vehicleId)`：`https://icar.nio.com/api/2/rvs/vehicle/<encodeURIComponent(id)>/status`，重复追加 17 个 `field`：`offcar_mode_status`、`special`、`connection`、`exterior`、`position`、`soc`、`hvac`、`ac_status`、`door`、`window`、`light_status`、`tyre`、`fota`，以及原来由 widget 提供的 `heating`、`maintain`、`lv_batt`、`frdg`，再加 `origin_app_id` 和 `token_app_id`，均为登录时用的 `1100518`（常量 `LOGIN_APP_ID`）。缺这两个参数时蔚来返回 `invalid_param`（`origin_app_id mismatch`），程序退回只带 widget 接口的数据，而 widget 没有胎压、胎温。加上之后同一登录能读回整包车况，包括 `tyre_status` 四轮胎压和胎温。
- `vehicle_warnings_url(brand, vehicleId)`（crates/nio-fetch/src/urls.rs）：`https://icar.nio.com/api/1/vehicle/{id}/alarm_for_app`，参数 `field=wti_alarm`、`origin_app_id` 和 `token_app_id` 为 `1100518`，签名与车况相同。返回 `data.wti_alarm[]`，为车机上正在显示的报警，没有时为空数组；取 `wti_info.app_display` 和 `description`。完整车况里没有这一项，所以每次读到完整车况后再读一次，放进 `data.alarm`（widget 自带）；读取失败不影响车况和登录。乐道读 `icar.onvo.cn` 上的同一路径，两个 app_id 参数为 `1100173`；萤火虫读 `icar.firefly.com.cn`，参数为 `1100512`（APP 2.11.0 的 `StatusApi.getRealtimeWTIAlarms`）。两家都未实车验证。
- 守卫模式的告警列表和录像（`/api/2/sec/rvs/offcar/notification`）只在 `icar.nio.com:4430` 上，要用手机 APP 里的客户端证书，没有证书时返回 `ssl_cert_error`，所以只用车况里的次数 `defender_mode_warn_count`。
- `widgetUrl(vehicleId)`：`https://app.nio.com/app/api/icar/v2/widget/info?vehicle_id=<id>&widget_size=large&widget_functions=rvs_set_doorlock,rvs_set_air_conditioner,rvs_set_tailgate,rvs_exe_findme`。
- 车辆请求经 `fetchWithSession` 走 `signedVehicleGet`；响应检查 `result_code` / `resultCode` 为 `success` 或 `0000`。`apps/session/account.ts#verify` 依次尝试 `status` 与 `widget` 两个来源；`readVehicle` 只白名单电量（0–100 才有效）、续航、充电状态/功率、里程、内外温、空调、锁车、门盖/车窗/胎压等字段，缺失读数保持 `null`。多车时 widget 响应必须带 `vehicle_id` 且与所选车辆一致。
- 手动模式（scripts/nio-api.ts）：无会话时可用 `NIO_VEHICLE_API_URL` / `NIO_API_URL` 指定完整 URL，或 `NIO_VEHICLE_API_MODE=widget` 走 `buildWidgetUrl`：参数与签名见 2.4，`widgetHeadersFromEnv` 生成请求头。`fetchFromApi` 要求 HTTP 成功且 `result_code` 为 `success` / `0000`（若存在），否则走 `classifyVehicleApiFailure`。

### 3.3 服务 / 换电订单（scripts/nio-change.ts、scripts/fetch-change.ts）

- 地址：`https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder`；可用 `NIO_CHANGE_API_BASE` 覆盖（`CHANGE_BASE`），或用 `NIO_CHANGE_API_URL` 指定完整 URL。`SERVICE_ORDER_URL` 为默认常量。
- 默认方法 `POST`（`NIO_CHANGE_API_METHOD` 可改 GET/HEAD）；默认请求体 `"{}"`（`NIO_CHANGE_API_BODY`）；头含 `User-Agent: NextevCar/6.3.0 (com.do1.WeiLaiApp; build:2586; iOS 26.2.1)`（网关依赖 App UA，缺失会报“用户名不能为空”）；Token 会话模式由 `fetchWithSession` 注入，无会话时按 `NIO_CHANGE_ACCESS_TOKEN`、`NIO_ACCESS_TOKEN`、`NIO_VEHICLE_ACCESS_TOKEN` 顺序收集并归一为 Bearer，认证失败按消息匹配重试备用 Token。
- 游标翻页（`usesCursorSync()` 在存在会话时为真；无会话默认 `cursor`，`NIO_CHANGE_API_MODE` 可设 `raw` / `params`）：`buildCursorPageUrl({offset, cursorTime, cursorId})` 先删除 `offset, limit, lastCursorCreateTime, lastCursorId, orderTypes`，补齐默认参数 `hash_type=sha256, lang=zh, region=US, tz_offset=28800, nioAppVersion=6.9.0, appVersion=5.31.0, orderConfVersion=5.31.0, app_ver=6.9.0, inProgressStatus=false, pagination_method=2`，再设置 `offset`、`limit=10`（`CURSOR_PAGE_SIZE`）以及有游标时的 `lastCursorCreateTime` / `lastCursorId`。最多 `CURSOR_MAX_PAGES = 200` 页，每页间隔 800ms（`CURSOR_PAGE_GAP_MS`）；遇到整页旧记录且无变化可提前结束增量同步，但最近 180 天里还有没结束的订单（`oipStatus` 不是 2，名称也不是已完成、已取消等）没翻到时继续往后翻，不然排在十条以后的订单会一直停在旧状态；乐道的列表也一样。
- 乐道账号先读乐道 APP 订单页（离线包 10099）用的地址：POST `https://gateway-front-external.nio.com/moat/1100023/n/a/oip/serviceOrder/getTabOrder`，JSON 请求体 `app_version, offset, limit, order_types`，头带 `x-request-brand: alps`，没有游标，按 `offset` 翻页。订单类型和蔚来相同（`pe_shaman_change` 等），字段可能是下划线写法，保存前转成驼峰；没写 `vehicleId` 的不猜是哪辆车，不记录、只写日志。不带登录请求返回 `auth_failed`，同一前缀下不存在的路径返回 `resource_not_found`，说明地址有效；**没有用乐道账号验证过**，第一页就被拒、格式不认识或订单都没写 `vehicleId` 时改用上面的蔚来地址；连不上不算被拒，下次再读。`change-ledger-state.json` 的 `ownList` 表示这份列表完整读过一次。萤火虫账号同样先读自己的地址，做法相同，差别见 3.11。

### 3.4 签到（scripts/nio-checkin.ts）

- 查询：`DEFAULT_CHECKIN_URL = https://gateway-front-external.nio.com/moat/10086//n/c/award/square?event=checkin&collection_id=1843940587332317185`（注意源码中的双斜杠，白名单查询时折叠）。GET，超时 15 秒，`redirect: "error"`。`result_code` / `resultCode` 须为 `success` 或 `0000`；`normalizeCheckinPayload` 要求响应可提取 `checked_in`（否则抛错），输出 `checked_in, continuous_days, server_time, request_id`。
- 提交：`SUBMIT_URL = https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin`，POST 时查询串追加 `app_id=10086` 与秒级 `timestamp`；`Content-Type: application/x-www-form-urlencoded`，body 固定 `event=checkin`。默认 UA 为 `NIO_CHECKIN_USER_AGENT` 或 iOS NIOApp UA。`credit_limit_reached` 原样返回供复查；`already_checked_in` / `repeat_checkin` 归一为 `checked_in: true`。
- 配置解析 `loadCheckinFetchConfig()`：有 `activeSession()` 时返回默认 URL 与 `Accept`/默认 UA（Authorization 由 `fetchWithSession` 注入）；否则读取手动 Token（`NIO_CHECKIN_ACCESS_TOKEN`、`NIO_VEHICLE_ACCESS_TOKEN`、`NIO_ACCESS_TOKEN` 依次回退），支持 `NIO_CHECKIN_API_URL`（若包含 `/award_cn/checkin` 则忽略）、`NIO_CHECKIN_API_HEADERS`（JSON 合并）、`NIO_CHECKIN_USER_AGENT` / `NIO_VEHICLE_USER_AGENT`，Authorization 经 `normalizeBearerToken` 归一。
- **日签卡**（crates/nio-mated/src/sign_card.rs）：APP 的新版福利中心（离线包 10655，nio-app-community-base-h5）在签到后读取卡片。正常情况下蔚来在签到后自己发卡，不点「收下日签卡」也会有（2027-01-02 用户确认）；页面在签到后等 0.8 秒重新读日历，卡没送到才调用领卡接口。前缀 `https://gateway-front-external.nio.com/moat/2001244`，带网页登录的 Bearer，网关代为签名，代码里没有用设备指纹。接口和字段取自 2026-12-16 之后的页面代码。2027-01-01 用真实账号调用领卡成功：签到约 2 秒后返回了当天的卡，也可能只是那时还没送到。补领前几天的卡，以及 `card/ack` 之后 APP 是否不再弹窗，还没有用真实账号确认：
  - GET `/n/c/csd-config/config?key=nio-community-h5.nio-community-h5.new-checkin-activity&biz_code=nio-h5-cn`：页面设置，`common.moc_id` 是活动编号（2026-12-31 为 `2120113138001854466`），不登录也能读；读不到时用代码里的这个编号
  - GET `/n/c/award/v2/square?moc_id=<活动编号>`：`calender[]`（蔚来的拼写）每天一项，含 `date_str`、`is_today`、`card`、`display_status`：`signed_with_card` 已有卡、`card_claimable` 已签到但卡没送到（页面写「卡片未送达」「手动领取」）、`signed_no_card` 已签到没有卡、`re_signable` 可补签、`today_unsigned`、`unsigned`、`future`；`today_card_popup` 表示今天的卡还没弹出过
  - POST `/n/a/gameplay/v1/moc/checkin_activity/card/claim`，JSON `{date_str}`：领一天的卡，返回 `status`（`issued` / `already_issued`）和 `card`（`slogan`、`name`、`image`）；真实返回的 `slogan` 是系列名（如「加电风景线海报系列」），不是单张卡的名字
  - POST `/n/a/gameplay/v1/moc/checkin_activity/card/ack`，JSON `{date_str}`：卡片弹窗显示过，按页面代码之后 APP 不再弹；结果写进运行日志，失败不重试
  - 同一页的补签 `/n/c/award/v2/re-checkin` 会用掉补签卡，兑换 `/n/a/gameplay/v1/brick/prize/exchange` 会用掉兑换卡，都不在允许的地址里；`moat/10086/n/a/award_cn/checkin/re-checkin` 会不会用掉补签卡不清楚，也不在里面
  - 当天结果单独记在账号目录的 `last-fetch-sign-card.json`，重试间隔和签到相同

### 3.5 福利中心（scripts/nio-welfare.ts）

网关前缀 `GATEWAY_PREFIX = https://gateway-front-external.nio.com/moat/10086`；常量 `WELFARE_COLLECTION_ID = "1843940587332317185"`、`WELFARE_BUSINESS_TYPE = "5"`、`WELFARE_CENTER_RESOURCE_ID = "5"`。`requestWelfare` 使用签到配置头（无配置抛错），POST 默认追加 `app_id=10086` 与秒级 `timestamp`（`gatewayParams: false` 时不加）；`result_code`/`resultCode` 为 `undefined` / `null` / `""` / `success` / `0000` 视为成功，否则抛 `福利接口失败: <message>`。超时 15 秒。

| 方法与路径 | 说明 |
|---|---|
| GET `/n/c/user/checkin/info` | 福利签到状态 |
| GET `/n/c/award/task/home?collection_id=1843940587332317185&event=checkin` | 福利任务首页 |
| GET `/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress?business_type=5` | 进行中任务 |
| GET `/n/a/app/bs/csd-task/in/v2/completed/page?business_type=5` | 已完成任务 |
| GET `/n/a/app/bs/csd-task/in/v2/page?resource_id=<id>&page_no=<n>` | 任务中心分页；`page_no` 从 1 起、每页 10 条，`has_more` 控制继续；默认最多 6 页，社群最多 2 页 |
| GET `/n/a/app/bs/csd-task/in/v2/detail?task_id=<id>` | 任务详情与领取记录 |
| GET `/n/a/csd/reward/config` | 积分余额配置 |
| GET `/n/a/csd_community/h5/community/joined` | 已加入社群 |
| GET `/n/c/csd-config/config?key=<ruleName>&biz_code=nio-h5-cn` | 浏览任务规则（`duration` 毫秒、`isReadComplate`） |
| POST `/c/award_cn/reparation` | 昨日补签；body 为空，`application/x-www-form-urlencoded` |
| POST `/n/a/app/bs/csd-task/in/v2/award/receive` | 领奖；JSON `{completed_id}` |
| POST `/n/a/app/bs/csd-task/in/v2/task/draw` | 领取任务；JSON `{task_id}`，`gatewayParams: false` |
| POST `/n/c/app/event/sync` | 浏览上报；JSON `{scene_code, time: Date.now(), biz_data}`，`gatewayParams: false` |

浏览任务目标链接必须为 `https`、主机为 `nio.com` 或其子域、路径以 `/content` 结尾，查询 `id` 必填、`type` 默认 `article`（`video` -> `browse_video`，其余 `browse_content`）、`ruleName` 可选；等待时长默认 15 秒，上限 120 秒。

### 3.6 活动、盲盒、NIO Radio

- **活动签到**（scripts/nio-activity.ts）：网关 `10086` 与活动列表网关 `2001244`。
  - GET `/n/a/csd-activity/collection/my_detail?activity_collection_id=<id>&channel_source=10086`（是否已报名）
  - GET `/n/a/csd-activity/collection/participation/detail?activity_collection_id=<id>`（场次列表）
  - GET `/n/a/csd-activity/collection/detail?activity_collection_id=<id>`（线上标记与签到时间；当前不在 `gatewayRoutes` 白名单）
  - POST `/n/a/csd-activity/checkin?activity_collection_id=<sceneId>`，JSON body `{}`；响应 `data.action_result === true` 才算成功，`data.checkin_credit` 截断为非负整数
  - GET `https://gateway-front-external.nio.com/moat/2001244/n/a/csd-activity/collection/list`（可选 `?last_id=<id>`，最多 3 页；解析 `data.blocks[].detail` 的 `activity_collection_id` / `title` / `online`）
- **盲盒**（scripts/nio-mystery-box.ts）：`MYSTERY_BOX_GATEWAY = https://gateway-front-external.nio.com/moat/2001244`。
  - GET `/n/a/app/interact/lottery/plan_info?lottery_plan_id=<planId>&is_major_event=false`；`MYSTERY_BOX_STATUS_ACTIVE = 1`（仅进行中可开盒）
  - POST `/n/a/app/interact/mystery_box/open`，JSON `{plan_id, channel_source: "Android"|"iOS", appver?, device_id?}`，必须带 `Black-Box` 头
  - POST `/n/a/app/interact/mystery_box/receive`，JSON `{mystery_box_id: drawingId}`；`prize_type` 为 `mall` / `car_mall` 的实物奖品不自动领取
  - 落地页：GET `/app/api/mercury/v1/landing-page/boxes`，POST `/app/api/mercury/v1/landing-page/open-box`（JSON `{box_code}`），POST `/app/api/mercury/v1/landing-page/open-box/batch`（JSON `{box_codes: "a,b"}`）
  - 群盲盒：`GROUP_BOX_GATEWAY = https://gateway-front-external.nio.com/moat/2001248`，POST `/v1/in/group-mystery-box/receive`，JSON `{group_id, mystery_box_instance_id}`
  - 默认每次计划最多开 `DEFAULT_MAX_OPENS = 10` 个；终态码集合 `TERMINAL_CODES = {task_finished, exceed_times, not_start, task_not_start, auth_failed, invalid_param, activity_not_exist}`；连续风控失败两次后停止，每次开盒都重新获取 Black-Box。
- **NIO Radio**（scripts/nio-radio.ts）：网关 `10086`，常量 `RADIO_EVENT = "listen"`、`RADIO_MODULE_ID = "114"`。
  - GET `/c/award_cn/checkin?event=listen`（状态）
  - POST `/c/award_cn/checkin`，`application/x-www-form-urlencoded`，body `event=listen`；`already_checked_in` / `repeat_checkin` 视为已签到
  - GET `/c/task_cn/home?module_id=114&event=listen`（收听日历奖励）
  - POST `/c/task_cn/award/receive`，JSON `{task_id, event: "listen", check_day}`；`result_code` 为 `success` / `0000` 或 `data === true` 视为成功
- **NIO Radio 节目单**（src/lib/radio.ts，只有 Mac 版的 `/tray.html` 使用）：GET `https://gateway-front-external.nio.com/moat/100914/v3/radio/list?pageSize=87`，由页面直接请求，不带登录信息，没有公开文档。
  - 响应 `result[]`：`audioId`、`audioName`、`albumName`、`albumPic` / `audioPic`、`duration`（毫秒）、`aacPlayUrl192` / `aacPlayUrl128` / `mp3PlayUrl64`。不到 1 分钟的是台呼，`audioType` 为 `3` 的是随机补进来的单曲（最多时有七十多首，多数是几年前的），都不列出；`http` 地址改成 `https`。
  - 打开电台时请求，之后至少间隔 30 分钟；失败时继续用上一次的节目单。
  - 音频和封面来自 `*.nio.com`；封面地址加 `?imageView2/2/w/<宽>` 取缩小的图。

### 3.7 高德逆地理编码（scripts/amap-geocode.ts）

- `amapReverseGeocode(lng, lat, key)`：GET `https://restapi.amap.com/v3/geocode/regeo`，query `key=<key>`、`location=${lng.toFixed(6)},${lat.toFixed(6)}`、`extensions=base`、`output=json`。HTTP 非 2xx 返回 `null`；仅 `status === "1"` 时取 `regeocode.formatted_address.trim()`，否则 `null`。
- 配置键：`NIO_AMAP_WEB_SERVICE_KEY` 控制服务端逆地理编码（`isAmapGeocodeConfigured`）。未配置时由服务端请求 `https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat=<wgs.lat>&lon=<wgs.lng>&zoom=18&accept-language=zh-CN`，`User-Agent` 为应用名称，每秒最多一次，结果按省、市、区、街道的顺序拼接。底图固定使用高德瓦片，不需要 Key，坐标为 GCJ-02：`https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=7&x={x}&y={y}&z={z}`。服务端接口 `/api/geocode/reverse` 失败返回 502 `amap_geocode_failed` 或 `osm_geocode_failed`，带可直接显示的 `message`，成功返回 `{ok:true, provider:"amap"|"osm", address}`。

### 3.7.1 蔚来充电地图（crates/nio-mated/src/stations.rs）

- 换电订单只有站名。后台按站名查坐标：POST `https://gateway-front-external.nio.com/moat/2001256/pe/powermap/h5/charge-map/v2/around/keywords/search?types=&app_ver=5.2.0&channel=official&client=pc&brand=nio&hash_type=sha256`，请求体 `{"city":"全国","keywords":<站名>,"types":""}`。这是公开页面 <https://chargermap.nio.com> 自己用的接口，没有公开文档；不带登录授权，`User-Agent` 为应用名称，每秒最多一次。
- 成功时 `result_code` 为 `success`，`data.search_results` 按类别分组。只取 `point_sub_type` 为 `PowerSwap`、站名去掉“蔚来换电站”、【】里的提示和标点后完全相同，且只有一个位置的结果；`location` 为 `经度,纬度`，GCJ-02，精确到约 100 米。
- 查到后存在 `vehicle_documents` 的 `swap_stations`，不再查询；没有收录的 30 天后再查。请求失败时停止本轮，约 10 分钟后重试。`NIO_PLACE_NAMES=0` 时不查询。
- 换电站现在的电池：车主在「换电档案」点开一座站时才读，不在后台读。先按站名搜索得到临时的 `id`，再 GET 同一服务的 `charge-map/v2/power-swap/detail?swap_id=<id>` 换成固定编号（`PS-NIO-…`，进程内记住），这两步不带登录；最后带登录和签名 GET `https://app.nio.com/app/api/pe/v2/power/swap/battery-list`，参数 `parking_lot_id` 和 `swap_id` 都是固定编号，另有 `vehicle_id`。乐道和萤火虫账号读同一个地址，用各自的签名，未实车验证：2027-01-01 不带登录试过，签名正确时走到登录校验（`auth_failed`），签名错误时返回 `sign_failed`；`app-alps.nio.com` 和 `app.firefly.com.cn` 上没有这个路径（404 `no Route matched`），2026-12-30 至 v2.14.0 乐道读的就是前者，所以一直读不到。搜索和详情两步仍用公共的蔚来充电地图（`brand=nio`），站名比较时去掉“乐道”。
- 返回只算适合这辆车的电池：`battery_valid_count` 可用、`battery_count` 总数（都是文字）、`wait_in_line` 排队、`nav_count` 正在前往；`battery_cap_level_sort_list[]` 按种类，`battery_tab_name` 形如 `长续 (2/3)`，其他车的电池形如 `其他 (12)`，每块不写型号（`lower_case_desc` 为空、`battery_cap_series_desc` 为“其他电池”、`battery_cap_level` 为 999），但仍有 `battery_cap_series`，靠它认出型号：0 和 3 为 70/75、2 为 400V 100、8 为 900V 102（真实回答里见过，同一仓位换一辆车查，编号不变）；6 为乐道 60、9 为乐道 85、1 为 84、4 为 150、5 为 50、7 为 42，来自蔚来 APP 置换估价页面的 `batteryPackageType` 对照表，它和前面四个编号一致；其中 6 和 9 已由车主在换电站上和 APP 对过，数量一致（2027-01-01），1、4、5、7 还没有核对过。`status` 为 4 且没有 `battery_occupied` 的算可用（写明“可用”的都是 4）；`battery_list[]` 的 `charging_time_desc` 为还要充的分钟数或 `可用`。

- **加电地图和长途规划**（crates/nio-mated/src/station_map.rs）：同一服务，不带登录授权，打开页面或车主点按钮时才请求。2026-12-31 实测。
  - `POST charge-map/v2/around?map_level=&latitude=&longitude=&distance=`，请求体 `{"filter_request":{"recharge|ps":null,"recharge|cs":null}}`，不写要哪几类时返回空列表。`map_level` 为 14 以上才有其他品牌的站，10 时只有换电站和蔚来充电站。每次回答都多带一座很远、没有 `crow_flight_distance` 的站，要去掉。`brand=onvo` 返回 `internal_error`，所以乐道也用 `brand=nio`。
  - `GET charge-map/v2/charge-station/detail?group_id=` 和 `power-swap/detail?swap_id=`：地址和固定编号。没有空闲桩数。
  - `POST charge-map/v1/power/suggest`，请求体 `{"city":"全国","keywords":<地名>}`，取 `data.pois[]`。
  - `POST charge-map/v2/energy-plan/multi`，请求体 `{orig, orig_poi_name, dest, dest_poi_name, avg_kilo_energy, full_battery_cap, model_type}`，位置为 `经度,纬度`。`full_battery_cap` 必须是整数，否则 `invalid_parameter`；70、75、85、100、102 这类在售的度数才会安排换电，73、84、91、95、97 只安排充电，所以页面用标称度数，并把电耗按“标称 ÷ 实际能用”调高。出发电量固定为 80%，试过几种参数名都不起作用。
  - 连续请求多时偶尔返回 `client_is_denied`，过一会儿再请求就正常；没有查到限制的规则。
- 没有采用的：`app.nio.com` 的 `/app/api/pe/v6/power/around` 有空闲桩数，但回答是加密的，要用 APP 里的密钥解开，不放进公开仓库；腾讯位置服务要用别人的 Key，也不采用。

### 3.7.2 软件版本名称（crates/nio-mated/src/releases.rs）

- 车况里的 `fota_status` 只有内部版本号和零件号。后台每 10 分钟检查一次，对每辆车的当前版本和上一个版本各查询一次：GET `https://icar.nio.com/api/1/package/releasenote`，参数 `vehicle_id`、`package_part_no`、`package_global_version`，签名同 2.3，但不带登录授权，授权部分按空字符串计算。没有公开文档；三个参数都必填，`vehicle_id` 不存在时返回 `invalid_param`。
- 成功时 `result_code` 为 `success`。`data.pretty_package_version` 为 `Cedar 2.0.0 CN`（显示时去掉 `CN`），`data.package_release_date` 为秒级时间戳，可能早于实际推送。
- `data.package_release_note.CN` 是更新说明的下载地址，但那台服务器要求蔚来签发的客户端证书，所以不下载，改用 3.7.3 的公告。
- 查到后存在 `vehicle_documents` 的 `releases`，不再查询；没有查到的一天后再查。请求失败时停止本轮，约 10 分钟后重试。

### 3.7.3 官方更新公告（crates/nio-mated/src/announcements.rs）

- 蔚来 APP 社区里，认证为“蔚来智能系统护林员”的账号（`account_id=448845749`）为多数版本发布「系统更新｜Cedar 雪松 2.0.0 发行公告」和更长的「版本说明书」。没有公开文档。
- 文章列表：GET `https://gateway-front-external.nio.com/moat/2001244/app/bs/mix/in/user/homepage/posts?account_id=<id>&last_id=<上一页的 last_id>`，需要登录授权，未登录返回 `auth_failed`。`data.blocks[]` 的 `id` 为文章编号，`detail.title` 为标题。每秒最多一页，最多 15 页，找齐就停。
- 正文：GET `https://gateway-front-external.nio.com/moat/10086/n/c/csd/content/detail?type=article&id=<编号>`，不带登录授权。`data.content.content[].attrs.html` 转成纯文字，标题以 `#` 开头，条目以 `•` 开头。
- 标题第一个版本号之前的英文字母和版本号都相同才算同一版本，所以 `Cedar S 2.0.0` 不会用到 `Cedar 2.0.0`。优先发行公告；只有图片时改用版本说明书，都没有文字时只保存链接。
- 结果存在 `global_settings` 的 `release_announcements`，找到后不再查询。没有公告的版本，发布 30 天内每天再查一次，之后每 30 天一次。请求失败时停止本轮，约 10 分钟后重试。

### 3.7.4 换电前后的电量、行程电耗和以前的记录（crates/nio-mated/src/nio_trips.rs）

- 换电订单只有价钱。蔚来为每段行程记录起止时的电量和剩余度数，换电前后的两段行程就是换下和换上的电池。地址和参数取自 APP 里「旅程」网页，没有公开文档。
- 都是 GET `https://gateway-front-external.nio.com/moat/1100461/api/1/vehicle/{车辆编号}/…`，需要登录授权，参数 `origin_app_id` 和 `token_app_id` 为登录时用的 `1100518`，`account_id` 为用户编号，另有 `lang`、`region`、`hash_type=sha256`，不用签名：
  - `journey_merge/month_journeys?month=YYYY-MM`：当月的行程，取 `journey_id`、`start_time`、`end_time`（秒）、`trip_odometer`，没有耗电。2023 年 12 月以前返回 `invalid_param`（`invalid month`）。APP 里按时间查的 `journey_merge/timing_journeys`（`query_time` 为秒，`query_order=-1` 往前查，`count` 为条数）也没有更早的：2027-01-01 用一辆 2022 年 12 月就有里程的车，查 2023-12-01 以前的 5 条，返回成功但 `detail` 为空。程序没有用它。
  - `journey_merge/{journey_id}`：一段行程，取 `start_soc` / `end_soc`、`start_dump_energy` / `end_dump_energy`（度）、`start_odo`（开始时的里程表）、`trip_odometer`、`trip_eng`（整段用掉的度数）、`dri_eng_pct`（其中行驶占百分之几，其余是空调、座舱和电子设备）、`reg_eng_pct`（回收的电占行驶耗电的百分比）、`rapid_acceleration` / `rapid_deceleration` / `rapid_swerve`（急加速、急减速、急转弯次数），以及 `track[]` 的 `timestamp`、`speed`（km/h）、`power_consumption`（功率，kW，回收时为负）、`np_status`（0 关、1 自适应巡航、2 Pilot、3 高速 NOP+、4 城区 NOP+）和 `latitude` / `longitude`（GCJ-02），约 10 秒一个点。
    - 在 APP 里合并过的行程 `is_comb` 为 `true`，`atom_trips_size` 为段数，`atom_trips[]` 是 APP「查看原旅程」列出的每一段，取 `start_time`（秒）、`journey_duration_by_minutes`、`end_time`、`trip_odometer` 和 `start_location` / `end_location`（同整条行程）。字段来自蔚来 APP 网页包（2027-01-01，离线包 `feat-202612-appid`）和乐道离线包 10662；自己的约 7,100 段行程 `is_comb` 都是 `false`，没有用真实的合并行程验证。
  - `month_detail?month=YYYY-MM`：月报，取 `daily[]` 的 `date`、`mileage`、`energy`（含停车耗电）。更早的月份也有；当月的 `daily` 是空的，月底之后才有。有些日子的 `energy` 比电池少掉的电多得多（2026-12 实测三辆车共 33 天多出 10 度以上，其中 32 天挨着充电或换电，有的整天没开），原因不明，所以行程读完的月份不用它。另取整月的 `swap_count`（换电次数）、`charge_count`（充电次数）和 `charge_energy`（充电度数），只用来和本应用的数字核对。2027-01-01 用三辆车的 78 个月比过：换电次数全部相同，里程每月相差不超过 2.3 km；充电度数多数相差 7% 以内，有一个月月报漏掉了一整次充电（电池的读数显示充了两次，月报只有一次），所以它也不能当作标准答案。上个月的月报 1 日就能读到（当天 17:40 已有）。
- 同一服务还有删除、合并行程等接口，登录授权只允许用于上面三个 GET。行程的起终点地址和轨迹存进 `trip_energy` 的 `route`（见 ADR 0025），整个回答压缩后存进 `trip-answers.db`（见 ADR 0037），都只留在本机。
- 预计到站时间为下单后 2 分钟。取相邻两段行程，前一段结束时间与预计到站时间相差至多 45 分钟，后一段在下单后出发，两段之间停留 0 至 24 小时。按到站时间偏差从小到大依次核对，跳过排队挪车，取第一组读数有效且剩余电量增加至少 3 kWh 的行程。换上更大容量的电池时，SOC 可以下降。结果存在 `vehicle_documents` 的 `swap_readings`，读到可信结果后不再查询。没有读到的，换电后 24 小时内每小时、之后每天再查，14 天后放弃。读取旧档案时，可用本机的 `trip_energy` 补齐缺失或不可信的读数。当月的每日里程每天更新一次。
- 以前的行程：从当月往前逐月列出，连续 6 个月没有行程就停，每个月读完后不再读（当月和刚结束的月份除外）。月报同样往前读，刚结束的月份还是空的时每天再读一次，直到月末后 15 天，用来补行程列表里没有的更早月份的每日里程。没有换电的车也读。蔚来不给看某一个月的行程列表或月报时，只跳过这一个月的这一项，一天后再问，其余月份照常读；被拒绝的月份也算在“连续 6 个月没有行程”里。最近一天拒绝了 3 个月、两天内又一个月都没读到，才算这辆车整个不给看。
- 行程电耗：每段行程都打开，先是近 90 天和每次升级前后 30 天里 5 km 以上的，再是其余的，都从新到旧。连续两次都打不开、而别的能打开的一段记为没有；一连三段都打不开时停下，一天后再读。每约 1 公里一小段，按平均速度归入每档 20 km/h，只保存各档的里程和度数。结果存在 `trip_energy`，每段只打开一次；早先版本打开过、没有存起止电量、路线或整个回答的会再打开一次，只差整个回答的排在最后，每分钟最多 30 段，从最早的开始。没有轨迹的一天后再问，最多三次。当月的行程列表每 6 小时更新一次；本应用记录到一段行程、蔚来的列表里还没有时，结束 15 分钟后和 1 小时后各多更新一次。
- 以前的充电：后一段行程开始时的电量比前一段结束时高 3% 以上，中间没有换电、没有本应用记录的充电，就算充过一次，度数是两边剩余度数的差。读取时现算，不写进 `energy_sessions`。
- 电池容量：剩余度数除以电量，电量 50% 以上时才用，按每次换电和每个月取中位数，存在 `vehicle_documents` 的 `measured_capacity`。变化超过 0.5 度时重算本应用记录的行程和充电。
- 每次请求前停 0.3 秒，每轮最多 60 次，有没读完的就接着下一轮，读完后每 10 分钟看一次。每轮先读各车的维保费用、行程列表、换电和月报，再逐段打开行程，新的订单因此不用等。停 0.3 秒时被蔚来拒绝或连不上，就当作请求太快：不记为没有，一分钟后从原处接着读，之后 300 次请求每次停 1 秒。放慢后中途断网也是一分钟后接着读，一开始就连不上或登录失效时约 10 分钟后重试，蔚来拒绝某辆车时一天后再试。已暂停记录的车不查询。

### 3.7.5 各省油价（crates/nio-mated/src/fuel_prices.rs）

- 「省下的油费」用 95 号油的省级零售价。来自东方财富网的公开油价表 <https://data.eastmoney.com/cjsj/oil_default.html>，接口没有公开文档：GET `https://datacenter-web.eastmoney.com/api/data/v1/get`，参数 `reportName=RPTA_WEB_YJ_JH`、`columns=CITYNAME,DIM_DATE,V95`、`pageSize=500`、`pageNumber`、`sortColumns=DIM_DATE,CITYNAME`、`sortTypes=-1,1`、`source=WEB`，不需要登录。
- `result.data[]` 每行是一个省份的一次调价：`CITYNAME` 为省份简称（31 个），`DIM_DATE` 为新价生效的日期，`V95` 为每升多少元。超过最后一页时返回 `code` 9201。
- 每次都读全国的表，请求里没有车辆和位置。省份在本机认：看近 200 段行程终点的地名以哪个省份开头，最多的就是；车主也可以自己选。
- 每天一次，读到上次的最新调价日为止；第一次读到最早一段行程那天的油价。失败时一小时后再试，继续用已有的油价。结果存在 `global_settings` 的 `fuel_prices`。
- 默认对比的油车和油耗写在 `src/lib/cost.ts` 的 `PETROL_CARS`，由美国环保署的综合油耗（fueleconomy.gov，`235.215 / comb08`）换算。

### 3.7.6 维保费用和实际状态（crates/nio-mated/src/repair_bills.rs）

- 订单列表里没有维保金额（`total_fee` 是没填数字的模板）。地址取自 APP 里「维保」订单详情网页，没有公开文档。
- 都是 GET `https://gateway-front-external.nio.com/moat/101684/v1/…`，登录授权和参数与 3.7.4 相同，不用签名：
  - `orders/{订单号}`：`data[]` 中 `key` 为 `report` 的一块，取 `value.charge_datas[]` 的 `total`（实付）和 `sub_order`（子订单号）；`key` 为 `order_base` 的一块，取 `value.status_name`（页面标题上的状态）。
  - `repair/maintenance-requirements-detail/{子订单号}/new`：取 `charge_detail` 的 `derate_amount`（权益抵扣）和 `coupon_deduction_amount`（卡券抵扣），`total` = 工时 + 物料 − 抵扣。
- 同一服务还有修改、取消订单、确认维修和付款等接口，登录授权只允许用于上面两个 GET。
- 乐道 APP 的维保详情网页（离线包 10149）用同样的路径和字段，网关编号是 `1100420`，转发到同一个服务。2026-12-10 的网页代码里查到，不带登录能走到鉴权；**没有用乐道账号验证过**，`status_name` 也只来自网页代码，没有见过真实返回。
- 萤火虫 APP 的同一个网页（离线包 10621）网关编号是 `2000135`（网页代码里的 `fyApi`），同样只确认了地址有效，**没有用萤火虫账号验证过**。
- 列表里没结束的订单每天也读一次。页面说已完成或已取消时，维保记录和服务订单都按页面显示（存在 `maintenance_bills` 的 `ended`）；页面上还没结束的，仍显示列表的状态。起因是一位乐道车主的维保早已结束，列表里仍是最初的状态（2027-01-01 反馈）。
- 费用只读已完成的订单，读到后不再查询；没有金额的每天再试一次，最多 14 次。先于换电和行程读取，共用同样的间隔和每轮 60 次的上限。结果存在 `vehicle_documents` 的 `maintenance_bills`，车主填写的存在 `maintenance_costs`，后者优先。

### 3.7.6.1 电池租金（crates/nio-mated/src/rent_bills.rs）

- 地址取自 APP 里「账单」网页（`nio-bill.nio.com/module_10626`），没有公开文档。都是 POST `https://gateway-front-external.nio.com/moat/2000158/v1/app/bill/…`，只读，登录授权和地址里的参数与 3.7.4 相同，不用签名：
  - `list`：`{ page_num, page_size, bill_type: "BaasBill" }`，取 `my_monthly_bills` 的 `total_page_num` 和 `list[]` 的 `staging_bill_no`、`bill_amount`、`bill_pay_status`（5 为已取消）、`bill_pay_status_desc`。
  - `detail`：`{ staging_bill_no, bill_type }`，取 `blocks[]` 中 `billBasicInfo` 的 `bill_amount`（优惠后）和 `duration_info` 的 `begin_date` / `end_date`（毫秒），以及 `app_fields.vin`。
- `bill_pay_status_desc` 含「省钱包」表示车主办了银行贷款付租金，蔚来注明以银行扣款为准，账单金额不一定是实际扣的钱。
- 同一服务还有付款、提前还款和授权扣款等接口，登录授权只允许用于上面两个地址。
- 每天查一次列表，每张账单的明细只打开一次，金额变了再打开。账单属于整个账号，按 VIN 对应订单里的车，已经卖掉的车也有。结果存在 `vehicle_documents` 的 `battery_rent`（乐道为 `battery_rent_onvo`，萤火虫为 `battery_rent_firefly`，同一个人的几个品牌各记各的；车辆为 `default`）：只保存 VIN、账期、金额和是否省钱包，不保存姓名、付款方式和发票。蔚来和乐道账号都查询（2026-12-31 起乐道也读，日历里没有实车验证）：乐道 APP 的「账单」离线包 10666（onvo-bill-fe）走同一个 `moat/2000158/v1/app/bill/…` 网关和同样的 `BaasBill` 类型，`origin_app_id`/`token_app_id` 是登录的 `1100173`，请求时网关按 `origin_app_id` 检查。萤火虫（离线包 10645）也是同一个网关和类型，app_id 为 `1100512`，另带 `X-Request-Brand: fy`，未验证。免费换电次数（3.7.6.2）仍只对蔚来账号读：乐道 APP 里没有对应的「服务和权益」接口。
- 账单在账期结束前几天才出，还没出账单的这一期按上一期的金额算；最后一期提前结束，或过了 5 天仍没有新账单，就不再算。车主填写过租金的日期不用账单。

### 3.7.6.2 免费换电次数（crates/nio-mated/src/free_swaps.rs）

有两个接口，都没有公开文档、只读、不用签名，登录授权和地址里的参数与 3.7.4 相同，只对蔚来账号查询。成功时 `resultCode` 为 `0000`。每辆车每天读一次第一个，读不到才用第二个。

**「我的权益」**（网页 `app.nio.com/app/app_interests_h5`，模块 10064）列出全部权益，包括每月 4 次、6 次的免费换电：GET `https://gateway-front-external.nio.com/moat/2001257/n/a/equity/center/getCardEquityList?vehicleId=…&accountId=…`，`accountId` 为登录的用户编号。同一服务还有权益转移，不在白名单里。

- `resultData.cardVoList[]` 每项一种权益：`equityName`、`equityCode`（免费换电 `free_battery_exchange`、异地加电 `outrange_charging`）、`totalAmount`、`usedAmount`、`residualAmount`（不限时都是 `-999`）、`unitText`（`次`、`度`、`GB`）、`equityBeginTime` / `equityEndTime`（毫秒）、`describe`、`useAvailable`（1 为不可用）和 `cardStyle.timeDescribeType`。取这两种代码或名称含「换电」、按次数计算或不限次数的。
- `timeDescribeType` 决定网页怎样写起止日：`current_cycle`「当前周期」、`current_month`「当前月份」、`current_year`「当前年份」、`year`「年度」是这一期的，`period`「有效期」是整个权益的。写着「每…」而起止日是有效期的，以及没有见过的写法，次数照用，日期当作不知道。
- 2027-01-02 用真实账号读过一次：异地加电每年 12 次、已用 10 次、剩 2 次，`current_cycle`，末日 2027-06-29，与下面的接口一致。**按月的免费换电没有读过**，写法来自网页代码和车主的截图。

**「服务和权益」**，和服务订单（3.3）是同一个服务：POST `https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/consumer/order/service/v3/init`。表单只有 `bizData`，内容为 `{"vehicleId": …}`，不需要车架号。

- `resultData.getConsumerInfos[]` 每项是一种权益，没有权益时为空数组。取 `useDetails[]` 中名称（`subGoodsName`，没有时用 `versionName`）含「加电」或「换电」、按次数计算或 `isUnlimited` 的一行：`total`、`usedTotal`，以及权益的 `stockBeginTime` / `stockEndTime`。家充桩等其他权益和按度数计算的不取。
- 实测只见过 `全年异地加电`，每年 12 次，`useDetailDescription` 为 `每年不超过12次 已用10次`，与订单里用了车主权益的换电一致。按月的没有见过。

**次数怎么算：**

- 读到以后的换电，从用的那种权益里扣：订单列表标了权益、没有名称的算异地加电，详情里写着「免费换电权益」的（3.7.6.3）算免费换电。用免费次数充电要等下次读到才会扣。被拒绝时继续用上次的次数和时间，直到它的最后一天。
- 有几种时显示还有剩余的；免费换电排在异地加电前面。
- 不限次数：接口里没有次数的，或换电订单最近还在用名称含「终身」的权益，之后有一次自己全额付钱就不再算（见 3.7.6.3）。接口里有免费换电的次数时以次数为准，因为蔚来把每月 6 次的也叫「终身免费换电权益(每月6次)」。
- 没有写明哪里能用，所以异地加电按以前的换电推断：免费的都在服务区或停车区，且在别处付过钱时，才说只有高速站能用。

### 3.7.6.3 每次换电的新增电量和实付（crates/nio-mated/src/swap_payments.rs）

- 订单列表（3.3）只有原价 `priceCash`；`isRight` 只标出用了异地加电的，用了免费换电权益的仍是 `false`。实付在订单详情里：GET `https://app.nio.com/app/api/pe/v1/swap/order/{订单号}`，只读，登录和签名与车况相同，取自 APP 换电网页（离线包 10629）。乐道 APP 用同一个网页和路径，主机是 `app-alps.nio.com`，签名是乐道的（3.10）；萤火虫（离线包 10203）的主机是 `app.firefly.com.cn`，签名是萤火虫的（3.11），未验证。只允许这一个地址，同一服务的开始换电、取消和付款都不允许。
- `data.energy` 是订单的新增电量（kWh），可以为 0 或负数，与 `is_paid` 无关。付款信息取 `is_paid`、`actual_price`（实付的钱）、`is_used_right`（用了车主权益）、`bind_pay_type.desc`（权益或优惠券的名称，如 `免费换电权益`、`车主异地加电权益`、`蔚来换电体验券`；没有而用了权益时用 `rights_type`）和 `power_bonus_paid`（加电补贴付的部分）。原价用订单列表的，用补贴付的旧订单详情里没有 `origin_price`。`is_free_swap` 在付了钱的订单里也是 `true`，不能用。
- 2026-12-31 用真实账号的 114 个订单核对：列表标出的 14 个详情里都用了权益；列表没有标出的，78 个用了 `免费换电权益`、实付 0，8 个用加电补贴或优惠券付了一部分或全部。
- 已完成的换电都读一次详情，包括列表标出权益、零元和旧版已读过付款信息的订单。只对有正价、列表未标权益且实付未知的订单同时取付款信息。被拒绝或仍需付款信息的一天后再问，最多 5 次；下单不到一天的，前两次只隔一小时，因为可能还没结算。订单列表读完后马上读最新的 3 个，其余的跟着行程一起读。每次间隔 0.5 秒，一轮最多 60 个，连续 3 个读不到详情就结束这一轮。断网不算读过，出错页的一小时后再问，不占次数。优惠券和加电补贴也按实付算，但不算权益。结果存在 `vehicle_documents` 的 `swap_payments`（属于整个账号，车辆为 `default`，已经卖掉的车也有），不保存车牌、地点和付款方式。乐道账号 2027-01-01 起也读：用假 token 试过，地址存在、签名通过，只在登录这一步被拒；**没有用乐道账号验证过**。`actual_price` 是文字也认。

### 3.7.7 行程的海拔（crates/nio-mated/src/terrain.rs）

- 地形数据是欧盟和欧洲空间局的 Copernicus GLO-90，放在亚马逊的公开数据里，不需要登录：GET `https://copernicus-dem-90m.s3.amazonaws.com/{名称}/{名称}.tif`，名称为 `Copernicus_DSM_COG_30_N36_00_E117_00_DEM` 这样的西南角经纬度，每块一度见方。没有陆地的一块返回 404，海拔当作 0。
- 只取文件开头的 2 MB，用其中 600 × 600 的一层（约 185 米一格），转成分米后存在数据目录的 `terrain/`，每块只下载一次。请求只说明是哪一块，不含路线、账号和车辆信息。`NIO_PLACE_NAMES=0` 时不下载。
- 5 km 以上的行程都算，用本机保存的路线（WGS-84）查海拔，保存爬升、下降、最低和最高海拔，以及每个点的海拔（见 ADR 0034）。不为此向蔚来请求。轨迹短于里程的八成时不算。下载失败时一小时后再试。
- 数据是地面的高度，不是路面的：0.7 公里以内的低谷当作桥填平；再按附近 1 公里的最高车速限制坡度（80 km/h 以上 3%，60 以上 4%，40 以上 6%，其余 8%），地面比这样的路高出 10 米以上的一段当作隧道，两端连成直线。10 米以下的起伏不计。这些数值用山区高速的真实行程试出来，让爬升和同一段的耗电最吻合。
- 数据来源须注明：produced using Copernicus WorldDEM-90 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved.

### 3.7.8 以前行程的气温（crates/nio-mated/src/weather.rs）

- Open-Meteo 的历史天气，不需要登录：GET `https://archive-api.open-meteo.com/v1/archive`，参数 `latitude`、`longitude`（保留一位小数，约 10 公里）、`start_date`、`end_date`（总是整个月，当月到今天为止）、`hourly=temperature_2m`、`timezone=GMT`。返回 `hourly.temperature_2m[]`，每小时一个数，单位 °C，没有数据时为 `null`。不含账号、车辆、行程和准确位置。`NIO_PLACE_NAMES=0` 时不查询。
- 只查本应用没有记录到、已经读到路线的行程，取出发地出发时和目的地到达时最接近整点的平均。一辆车的行程都知道路线后就开始，不等车速和功率，每个地区每个月只问一次；三辆车约三年的行程共 277 次，约 5 分钟。每次之间停 0.3 秒（免费额度为每分钟 600 次、每天 10,000 次，仅限非商业使用）。
- 请求失败时一小时后再试，没有数据时一天后再试；400（没有这个地点或日期）当作没有数据。查到的存进 `trip_energy` 的 `outside_temp`，不再查询。
- 与车上的读数比较（只有 2026-12-26 至 30 日，三辆车 39 段行程）：车上中位高 1.9 °C，三分之二相差 3 °C 以内。所以同一天有车辆采样时不用天气数据。
- 数据来源须注明：Weather data by Open-Meteo.com（CC BY 4.0）。

### 3.7.9 辅助驾驶的用量和里程碑（crates/nio-mated/src/assisted_driving.rs）

- 地址取自 APP「爱车 - 智能辅助驾驶」网页（`adop.nio.com/module_10044/user-sub-h5`），没有公开文档。都是 GET `https://gateway-front-external.nio.com/moat/1100461/api/…`，登录授权和参数与 3.7.4 相同，另加 `vehicle_id`，不用签名：
  - `1/vehicle/tele/achievement`：取 `nop_consecutive_checkin_days`、`nop_max_consecutive_checkin_days`（连续打卡天数）。
  - `1/vehicle/tele/achievement/detail?type=`：`nop_distance`、`nop_duration`、`zero_nop_brake_trip_count`、`zero_touch_trip_count`、`sapa_count` 各一次，取 `milestone[]` 的 `value`、`status`、`achieve_times`（秒）、`percent`（多少车主做到）和 `progress`（只在下一级上有）。
  - `2/rvs/vehicle/smart_driving_mileage/query_statistic`：不带时间为提车至今；带 `start_time`、`end_time`（`YYYY-MM-DD HH:MM:SS`）时为那段时间。日期不存在或晚于现在时返回 `invalid_param`。取 `total_mileage`、`all_mileage`、`data_list[]` 的 `name` / `mileage`（`高速NOP+`、`城区NOP+`，2026-03-20 以前合为 `NOP+`，其余为 `NP+`），以及零介入、零重刹行程和智能泊车、一把泊入的次数。
  - `2/rvs/vehicle/smart_driving_mileage/query_last_range?last_day_count=`：每天的 `mileage`（整公里）和 `duration`（秒）。第一次读 4000 天，以后读 60 天。
- 蔚来次日更新，当天都是 0。每 8 小时读一次；过去的月份读一次，月底两天后不再变。结果存在 `vehicle_documents` 的 `assisted_driving`。只对蔚来账号查询。
- 连续打卡满 2 天的车，北京时间 17–23 点每 2 小时看一次当天的行程（3.7.4）的 `nop_duration`，用过之后不再看，存在 `assisted_today`。

### 3.8 库存监控（scripts/stock-watch.ts）

- 默认商品：`DEFAULT_TARGETS` 中 `swap`（换电券）与 `drive`（驾享券），链接均为 `https://vtravel.link2shops.com/yiyuan/#/detail?activityId=...&goodsId=...&channelId=73b34182aaed4559b56e5504801f557b&platformTp=T0098|T0099`；`NIO_STOCK_WATCH_URL` 可覆盖 `swap` 链接。
- 查询接口：`POST https://vtravel.link2shops.com/vfuliApi/api/client/ypJyActivity/goodsDetail`，JSON 为 `{activityId, goodsId, channelId, platformTp}`（由商品链接 hash 或 search 解析）；超时 15 秒。请求头：`Content-Type: application/json`、Chrome UA、`Referer: https://vtravel.link2shops.com/yiyuan/`、`Origin: https://vtravel.link2shops.com`、`Cookie`、`token`（若配置）。
- 认证：`NIO_STOCK_WATCH_COOKIE` 与 `NIO_STOCK_WATCH_TOKEN`。Cookie 构建时删除已有的 `SZCRtoken` 段，再以 `SZCRtoken=<NIO_STOCK_WATCH_TOKEN>` 追加；配置 Token 时同时发送 `token` 头。
- 判定：响应数字 `code` 必须为 `0`，否则视为错误；在 `goodsMap`（或递归找到的带 `stock`/`stockStatus` 的对象）中，`stock > 0` 或 `stockStatus === 1` 即 `in_stock`；无匹配且未登录为 `unknown`（无法确认（未登录）），无匹配但已登录也为 `unknown`。响应指纹为 `JSON.stringify({id, name, stock, stockStatus, btnName, jumpBtnName, soldOutPrompt})`。`alert` 只在重新有货时置真，直到送达、确认或又没货；有货时只是数量变化、中间有一次检查失败，都不算。Mac 应用的通知队列没有设置时（Docker 版），提醒写进 `notices.json`，由连接的 Mac 和手机应用取走。请求不跟随跳转，以免把 `token` 交给别的服务器。轮询间隔最小 60 秒、默认 300 秒（`NIO_STOCK_WATCH_POLL_SEC`），状态写入 `${dataDir}/stock-watch.json`。

### 3.9 第三方：同盾（palm.nio.com）与网易验证码

- **同盾 Black-Box**：主机 `palm.nio.com`、`partner: "nio"`；蔚来盲盒 `appName: "community-app-h5"`，乐道「每日乐到」`appName: "alps-personalized-marketing-h5"`（乐道页面 `https://app.onvo.cn` 下纯算据此选择 `appName` 与 `Referer` 源）。浏览器页面加载 `https://palm.nio.com/static/fm.js?t=<(Date.now()/36e5).toFixed(0)>`，设置 `window._fmOpt = { partner:"nio", appName, fpHost: host, success: blackbox => ... }`，由回调返回 26 字符指纹。
  - 蔚来盲盒页面默认 `LOTTERY_PAGE = https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page`，附加 `is_nav_show=false`、`wv=lg` 与 `drawing_task_id=<planId>`；可用 `NIO_MYSTERY_BOX_PAGE_URL` 覆盖（覆盖后不追加默认展示参数）。
  - Mac 桌面壳（src-tauri/src/fingerprint.rs）：`nio-mated` 经 `NIO_DESKTOP_FINGERPRINT_SOCKET` 发送 `{page, token, user_agent}`，桌面壳在隐藏的系统 WebView 里以 Chrome 131 macOS UA 打开目标页。采集前写入目标主机 Cookie：蔚来写 `nio-token-c`，乐道写 `alps-account-info`（`encodeURIComponent(JSON.stringify({access_token}))`，乐道 H5 据此避免跳转登录）。注入脚本只在精确的目标 `host` 和 `path` 上执行一次，主框架导航也只放行同一 host 与 path，`auth.onvo.cn/login` 等登录跳转会被拦截，不会在错误页面生成指纹。
  - 回退与覆盖：`NIO_MYSTERY_BOX_BLACKBOX` 非空时直接使用手工值（蔚来盲盒与乐道每日乐到通用）；桌面 socket 失败或超时时自动回退纯 Rust 生成（Docker/无 socket 时直接用纯算）。纯算指纹保存在本安装 `dataDir/login-device-profile.json`（每安装随机种子，0600），并把同盾返回的 `xxid` 按 `app_name` 保存在 `blackbox-xxid.json`（0600），下次作为字段 `e` 回传（与官方 SDK 持久化方式一致）。纯算合成的设备画像由种子稳定派生，不含仓库内置的真实设备字段。
- **网易验证码**（src/components/NioAccountPanel.tsx）：脚本 `https://cstaticdun.126.net/load.min.js?t=<floor(Date.now()/60000)>`，`CAPTCHA_ID = "7dbe434c7764491daa9aea89c26f4836"`。初始化 `window.initNECaptcha({ captchaId, element: "#nio-panel-captcha", mode: "embed", width: "auto", maxWidth: "320px", protocol: "https", lang: "zh-CN", onVerify, onError })`，`onVerify` 的 `validate` 作为 ticket，随后以 `{ id: captchaId, ticket, type: "netease" }` 传回 `sendLoginCode`；网关请求字段为 `captcha_id`、`captcha_ticket`、`captcha_type`（缺省 `"netease"`）。

### 3.10 乐道（ONVO）

乐道是蔚来旗下品牌，APP 与蔚来同源但账号和接口分开：`app_id=101549`、`app_ver=2.11.1`，已登录的车况和车辆列表走 `icar.onvo.cn`，登录网关走 `app-alps.nio.com`（网关本身仍是 `gateway-front-external.nio.com/moat/{app_id}` 的转发目标）。以下配置在 2026-12-30 从 ONVO 安卓 2.11.1 抓包与反编译确认，并用真实账号和在线请求验证签名。

- **登录（网页版可用）**：网关 `https://gateway-front-external.nio.com/moat/1100173`，`origin_app_id=1100173`，`hash_type=sha256`；接口路径与蔚来网页版相同：`/n/a/user/access/verification_code`、`/n/a/user/access/h5/login`。短信登录返回 `data.account_login_info.{access_token,refresh_token,account_id,access_expires_at,expires_at}`。
- **APP 登录接口**（APP 走的是 101549）：`POST https://app-alps.nio.com/n/a/user/encryption/access/verification_code` 与 `/n/a/user/encryption/access/app/login`，表单 `application/x-www-form-urlencoded`，请求带 `app_ver=2.11.1&language=zh-CN&region=cn&hash_type=sha256&app_id=101549&lang=zh-cn&app_channel=tencent&device_id=…&timestamp=…&nonce=…&sign=…`，响应 `data.account_id`、`data.access_token`。
- **签名**：SHA-256（`hash_type=sha256`）。原文 `METHOD + path + "?" + 按 key 排序的 "k=v" 用 & 连接（去掉 sign/sig）+ appSecret + Authorization 头`，`sign=sha256_hex(原文)`。`appSecret = f7C1a44ebddd2bf6f26Ec5cdfd40ca4e`（来自 APP 启动模块的 `AppContext.getAppSecret()`，运行时解密）。乐道没有蔚来的 `2bc9b00f…` 盐值，也不能用 MD5。
- **车辆列表**：`GET https://icar.onvo.cn/api/1/poseidon/switch/cars`，参数 `account_id`、`subscribe_query=true` 加公共参数，签名同上。请求必须带 `origin_app_id` 和 `token_app_id`，都是网页登录的 `1100173`，与签名用的 `app_id=101549` 不同；缺任何一个都返回 `invalid_param`（`origin_app_id mismatch`），车况接口也一样。`data` 是平铺数组：`{account_id, display_name, resource（车图地址）, vehicle_order_no, data_type, order_source}`；车图在 `resource` 字段（蔚来是 `image`），域名 `cdn-hydrus.nio.com`。
- **车型**：乐道车型为 `L60`、`L80`、`L90`（`L80` 2026 年上市），名称形如“L90 六座版Pro”。`crates/nio-fetch/src/vehicles.rs#model_from_labels` 已能识别这三个代号。
- **行程（官方记录）**：乐道 H5 行程页（离线包 10662）走 `https://gateway-front-external.nio.com/onvo/moat/2000563/api/1/vehicle/<车>/journey_merge/month_journeys?month=YYYY-MM`、`journey_merge/{journey_id}`、`month_detail`，`origin_app_id` 和 `token_app_id` 为 `1100173`；网关把它转给 `icar.onvo.cn` 并自己签名。匿名请求返回 `api_not_accessible`（不是 `PATH_NOT_ALLOWED`），说明路径在签名白名单里。2026-12-30 起程序对乐道账号用这个前缀读行程（`crates/nio-mated/src/nio_trips.rs` 的 `ONVO_BASE_URL`），GET 只读；返回结构和蔚来相同（H5 里的字段名一致）。未实车验证。`api_not_accessible`、`permission_denied` 是拒绝，不是“这个月没有行程”：只跳过被拒绝的那一项，第二天再试，见 3.7.4（v2.19.0 及以前当天不再问这辆车，更早的月份就一直读不到；2027-01-02 一位乐道车主只有最近三个月的里程，哪一项被拒绝没有查到）。乐道 APP 的行程页不用 `month_detail`，每月汇总读的是 `trip_monthly`，并把 `resource_not_found` 和 `permission_denied` 都显示成 0；程序没有用它。乐道的维保详情走 `moat/1100420`，见 3.7.6；租电账单两家都读，见 3.7.6.1。
- **福利任务**：乐道 APP 的福利中心（离线包 10116，alps-app-welfare-center）用 `https://gateway-front-external.nio.com/onvo/moat/2001251/n/a/csd-task/v2/in_progress/page` 和 `finished/page`，参数 `business_type=105`、`hash_type=sha256`，请求头只要网页登录的 `Authorization: Bearer`，网关代为签名。2026-12-31 用真实乐道账号（只有订单、没有提车）读通：进行中的 `data` 直接是数组，已结束的是 `{ has_more, items }`。字段和 `step_status` 的含义与蔚来 3.5 相同，时间是毫秒，`check_time` 为完成时间；当时没有进行中的任务，所以进行中的字段只按 APP 代码和已结束的样本推断。领奖为 POST `award/receive`，JSON `{completed_id}`（福利中心列表的写法；任务详情页写的是 `record_id`），出自 APP 代码，还没有用真实奖励验证。领取任务（`task/draw`）不在白名单里。代码在 `crates/nio-mated/src/onvo_welfare.rs`。
- **每日乐到（每天刮一张卡，也是乐道的签到）**：APP 首页的「每日乐到」和我的页的「福利抽奖」都打开离线包 10014 的 `hundred-day-marketing`。2026-12-31 用真实乐道账号刮通，5 积分已到账。前缀都是 `https://gateway-front-external.nio.com/onvo/moat/2001251/n/a`，参数 `hash_type=sha256`，带网页登录的 Bearer：
  1. GET `/gameplay/v1/moc/arrange/detail?arrange_code=moc_daily_onvo_detail_v2`：`checked_in` 为今天刮过没有，`check_in_task_schedule{finished_times,times}` 为连续天数和一轮的天数（7 天，满一轮多一次机会），`cur_lottery{id,remain_times}` 为今天的卡，刮完后为空。
  2. POST `/app/interact/mystery_box/open`，JSON `{plan_id, display_tag: 1, channel_source}`，请求头要 `Black-Box`（同盾指纹，`appName` 为 `alps-personalized-marketing-h5`）。返回 `prize_id`（没中奖时没有）、`show_name`、`prize_type`、`mystery_box_id`。
  3. POST `/gameplay/v1/moc/daily_onvo/mystery_box/expose`，JSON `{mystery_box_id}`，`data` 为空。
  4. POST `/app/interact/mystery_box/receive`，JSON `{mystery_box_id}`，`issue_status` 1 未领取、2 已领取、3 已过期；商城奖品（`mall`、`car_mall`）要在 APP 里填地址，不调用这一步。
  指纹 `appName=alps-personalized-marketing-h5`。首次验证由 Mac 的系统 WebKit 生成并刮通；Mac WebView 与纯算两条路径的指纹参数已对齐（同一 UA、`channel_source` 与外部 H5 一致）。纯算路径已实测 `profile.json` 返回 `000` 并签发 26 位 Black-Box，但乐道 `open` 网关是否接受纯算指纹尚未在真实账号上验证。`open` 被拒绝时错误信息附带 `result_code`（如 `操作异常（risk）`），被拒仍当天停下；指纹本身没取到时不消耗机会，下一轮再试。
- **换电站电池**：见 3.7.1 末尾，和蔚来读同一个地址，用乐道签名。乐道车用的也是名为 `… 蔚来换电站` 的站：2026-12-31 在公共地图上抽查 427 座，没有一座名字里带“乐道”，乐道 APP 里的站名也是这样写的。未实车验证。
- **车况接口**：按公开项目 `hang_nio_to_death` 的信息，乐道实时车况也是 `https://icar.onvo.cn/api/2/rvs/vehicle/<id>/status`，请求字段为 `offcar_mode_status`、`special`、`connection`、`exterior`、`position`、`soc`、`hvac`、`door`（那个项目没有替乐道请求 `tyre`/`window`/`heating`）。程序另外请求 `tyre` 和 `window`：蔚来安卓 APP 6.11.1 里与乐道共用的车况代码向每个品牌请求同一组 27 个字段，含这两项，还单独列了乐道的胎压报警编号；乐道会不会返回还没有实车确认，整个请求被拒绝或读不出电量时，改用原来的 8 项再问一次，之后一小时内不再带这些字段。另外 16 项（`light`、`window`、`fota`、`maintain`、`heating`、`mix_auth`、`tyre`、`remote_operate_status`、`frdg`、`nearby_car_ctrl`、`key`、`trip_share_status`、`offcar_power_swap_status`、`power_swap_order`、`charge_status_order`、`lv_batt`）出自乐道安卓 APP 2.11.1 的 `com/nio/mp/vehicle/status/StatusField` 枚举（共 24 项，含原来的 8 项），轮询（`StatusLooperImpl` → `/api/2/rvs/vehicle/{id}/status`）的字段过滤为空，即 APP 自己每轮都请求全部 24 项。2026-12-30 用只有一个 L90 订单（`vehicle_order_no`，列表无 `vehicle_id`）的账号实测，带正确签名与 `origin_app_id` / `token_app_id` 均返回 `api_not_accessible`，说明该接口需要已绑定的实车。响应结构按公开项目实现推测为与蔚来相同的 `data.status.*_status`，兼容解析与 fixture 见 `fixtures/onvo/status.json`；2026-12-30 一位 L80 车主反馈（[#181](https://github.com/icekale/nio-mate/issues/181)），补上这两个参数后车辆列表和车况都能读到；我们自己没有实车核对过每个字段。

### 3.11 萤火虫（Firefly）

萤火虫的账号和接口与蔚来、乐道分开，内部代号 `fy`（乐道是 `alps`）。`NIO_BRAND=firefly`（或 `fy`、`萤火虫`）。2026-12-30 从萤火虫安卓 APP 2.11.0 抓包与内存扫描取得签名密钥，并用真实账号和在线请求验证了网页登录与车辆列表。**车况尚未用实车验证**（测试账号只有订单、没有 `vehicle_id`）。

- **APP 签名**：`app_id=101987`、`app_ver=2.11.0`、`hash_type=sha256`，UA `Dalvik/2.1.0 (Linux; U; Android 16; PJD110 Build/BP2A.250605.015)/2.11.0-Lifestyle-Android`，公共参数 `app_channel=tencent`、`lang=zh-cn`、`language=zh-CN`、`region=cn`、`device_id`、`timestamp`。原文 `METHOD + path + "?" + 按 key 排序的 "k=v" 用 & 连接（去掉 sign/sig；POST 另加 `jsonBody`）+ appSecret + Authorization 头`，`sign=sha256_hex(原文)`。`appSecret = 6306b657e9144b33c3b5b809d985a3c6`（APP 运行时内存中取得，已用抓到的 POST 请求验算）。密钥与蔚来、乐道都不同。
- **登录（网页版，已实测）**：网关 `https://gateway-front-external.nio.com/moat/1100512`，`origin_app_id=1100512`，`hash_type=sha256`，路径 `/n/a/user/access/verification_code`、`/n/a/user/access/h5/login`（JSON，`authentication_type=mobile_verification_code`，`Black-Box: fyhb001`）。响应 `data.account_login_info.{account_id,access_token,refresh_token,access_expires_at,…}`。网页没有密码登录。
- **车辆列表（已实测）**：`GET https://icar.firefly.com.cn/api/1/poseidon/switch/cars?account_id=…&subscribe_query=true`，签名用 `app_id=101987`，但必须另带 `origin_app_id=1100512&token_app_id=1100512`（网页登录的 token 属于 1100512；不带或带 101987 返回 `invalid_param` / `appid_need_login`）。`data` 是平铺数组：`{account_id, display_name, resource（车图地址）, vehicle_order_no, data_type, order_source, is_founding_edition}`；车图在 `resource` 字段（`cdn-hydrus.nio.com`）。只有订单的车没有 `vehicle_id`。
- **车况（按公开真实响应样本对照，未用实车在线验证）**：`GET https://icar.firefly.com.cn/api/2/rvs/vehicle/<id>/status?field=…`，APP 请求 26 个字段（`offcar_mode_status special connection exterior position soc hvac door window light tyre fota heating maintain lv_batt frdg remote_operate_status key mix_auth device_status mode power_swap_order trip_share_status charge_status_order offcar_power_swap_status nearby_car_ctrl`）。只有订单的账号调用返回 403 `api_not_accessible`（与乐道相同）。公开项目 `vvlang/Firefly` 的一次真实响应（2026-12-24 抓包，已脱敏）显示响应各段直接平铺在 `data.*_status`，没有 `data.status` 一层；包含 `mode_status`（整车模式）、`key_status`、`light_status`、`heating_status`（方向盘/前排座椅加热通风/电池保温）、`window_status`（含天窗、后视镜）、`fota_status`、`maintain_status` 等，`sample_time` 是毫秒。官方 APP 内存中也能找到同样的字段名。该响应已作为 `fixtures/firefly/status.json`（只替换了 `vehicle_id`），前后端归一化测试都基于它；`mode` 已加入平铺段映射。
- **电池**：42.1 kWh（CLTC 420 km，第三方实测可用约 39.5 kWh），2026-10 起另有 60 kWh（560 km）。未填写容量时先按 42.1 kWh 算，60 kWh 的车需要自己改。
- **行程、订单、账单、维保、换电详情（2027-01-01 起读取，都没有用萤火虫账号验证过）**：地址取自萤火虫 APP 2.11.0 的离线包，返回结构按网页代码和蔚来相同处理，只读。用虚构编号、不带有效登录试过，每个地址都能走到登录或权限检查，说明路径有效。`origin_app_id` 和 `token_app_id` 都是 `1100512`，走网关的请求另带 `X-Request-Brand: fy`。
  - 行程（离线包 18890）：`https://gateway-front-external.nio.com/moat/2001390/api/1/vehicle/<车>/journey_merge/month_journeys?month=YYYY-MM`、`journey_merge/{journey_id}`、`month_detail`，网关转给 `icar.firefly.com.cn`。同一个网页按品牌选网关：蔚来 `2001389`、乐道 `2001392`、萤火虫 `2001390`；前两家仍用原来的 `1100461` 和 `2000563`。
  - 换电和服务订单（离线包 10192）：POST `https://gateway-front-external.nio.com/firefly/moat/2001399/n/a/oip/serviceOrder/getTabOrder`，JSON 请求体 `appVersion`（`1.0.2`）、`offset`、`limit`、`orderTypes`，乐道的是下划线写法。读不到时改用蔚来地址，规则同 3.3 的乐道。
  - 电池租金账单见 3.7.6.1，维保费用见 3.7.6，每次换电的实付和电量见 3.7.6.3，车辆报警见 3.2，换电站电池见 3.7.1。
  - 没有读：辅助驾驶统计和免费换电次数（没找到萤火虫 APP 里对应的地址）。
- **每日签到（2027-01-01 用真实账号签通，账号下没有车也能签）**：`https://app.firefly.com.cn/n/c/user/award/checkin`，取自萤火虫 APP 2.11.0「我的」页的代码（crates/nio-mated/src/firefly_welfare.rs）。GET 查今天的状态，不会签到；POST 表单 `event=checkin` 签到，没有设备指纹。两个请求返回的结构相同。
  - 带网页登录的 Bearer 和上面的 APP 签名（`origin_app_id`、`token_app_id` 都是 `1100512`），另带 `X-Request-Brand: fy`。POST 的表单字段要和地址里的参数一起排序签名，但只放在请求体里；漏签时返回 403 `sign_failed`。
  - `data.checkin`：`checked_in`、`continuous_checkin_days`、`accumulate_days`、`can_compensate`。`data.moment` 是当天的问候图文，没有用。`checked_in` 不是明确的 `false` 时不提交。
  - 已经签过再 POST 返回 `success` 和同样的 `checkin`，天数不会多算（2027-01-01 实测）。签到有没有积分没有试过；补签（`/n/a/award_cn/checkin/re-checkin`）没有接。
- **萤光赛季（「萤光计划」，2027-01-01 用真实账号读过）**：取自萤火虫 APP 2.11.0 离线包 10191，都走网关 `https://gateway-front-external.nio.com/firefly/moat/2001347`，带网页登录的 Bearer，参数 `hash_type=sha256`、`origin_app_id` 和 `token_app_id` 为 `1100512`，不用签名。
  - GET `/n/a/gameplay/lumin-season/task_center`：`data.season` 有 `moc_id`、`name`、`status`（`PROCESSING` 为进行中）、`signed_up`、`glow_value`（萤光值）、`end_time`。
  - PUT `/n/a/gameplay/visitor/v1/brick/task/list/schedule`，JSON `{moc_type:"lumin_season", moc_id, brick_page_scope:"default", relation_type:0}`，只读：`data.task_list[]` 有 `task_id`、`task_name`、`task_description`、`show_status`（0 未开始、1 进行中、2 已结束）、`records[0].schedules[0].{finished_times,times}`，`task_tags` 是 JSON 字符串，`tag_type` 为 `value` 的是萤光值。
  - 浏览文章：POST `/n/c/csd/counter`，JSON `{action:"view", entity_type:"pgc", resource_id, device_id}`。同一个地址也用来点赞，程序只发 `view`。浏览商品：POST `/n/c/app/event/sync`，JSON `{scene_code:"browse_product", time, biz_data:{item_code, sku_code, biz_code}}`，`biz_code` 用「萤造」的 `PT003`。
  - 文章和商品从社区搜索取：GET `https://app.firefly.com.cn/n/c/csd/search/augment/tabular`（签名同车况），`model` 为 `app_pgc`（文章，`detail.content_id`）或 `app_nio_life`（萤造商品，`detail.id` 和 `detail.sku_code`），另有 `query_word`、`size`。
  - 验证到哪一步：只有订单、没提车的账号只分到“本人首试”和“邀约首试”两项，没有浏览任务。用它上报 10 篇文章和 13 个商品都返回 `success`，文章进了 APP 的「我的浏览」，萤光值没有增加。**有浏览任务的账号能不能算完成，还没有验证过**；任务没有类型字段，靠名称和说明里的字识别，用的是官方规则里的写法。
  - 没有接：参加赛季（`/n/a/gameplay/v1/brick/sign_up/create`）和兑换（`/n/a/gameplay/v1/brick/prize/exchange`），不在白名单里。
- **车型**：名称含 `firefly` 或 `萤火虫` 时记为 `Firefly`；车图接受 `*.nio.com` 与 `*.firefly.com.cn`。

## 4. 通知 payload 与发送行为

实现：crates/nio-mated/src/push.rs（最初移植自 scripts/notify.ts）。Telegram：`POST https://api.telegram.org/bot<NIO_TELEGRAM_BOT_TOKEN>/sendMessage`，内容 `{ chat_id, text }`，`text` 最多 4096 字；返回 `ok: false` 或飞书、企业微信、钉钉返回非 0 的错误码都算没有送达。配置项 `NIO_NOTIFY_WEBHOOK`（`notifyConfigured()` 判定 `trim()` 后非空）。

`notificationPayload(url, title, body, tag)` 先计算 `text = body ? \`${title}\n${body}\` : title`，按 URL 顺序匹配：

| URL 匹配（大小写不敏感） | 返回对象（JSON） |
|---|---|
| `/open\.(feishu|larksuite)\.cn/i` | `{"msg_type":"text","content":{"text":"<text>"}}` |
| `/qyapi\.weixin\.qq\.com/i` | `{"msgtype":"text","text":{"content":"<text>"}}` |
| `/oapi\.dingtalk\.com/i` | `{"msgtype":"text","text":{"content":"<text>"}}` |
| 其余 | `{"title":"<title>","body":"<body>","text":"<text>","tag":"<tag>","at":<Date.now()>}` |

- 飞书正则只匹配 `open.feishu.cn` 与 `open.larksuite.cn`；`open.larksuite.com` 目前落到通用 JSON。企业微信与钉钉的 payload 形状相同。通用 JSON 不包含请求 URL；`at` 为调用时 `Date.now()`。夹具 fixtures/external/notifications.json 固定 `now = 1760000000000` 及每类 URL 的预期输出；测试同时断言 `notifyConfigured` 的空值/空白行为。
- `notify(title, body = "", tag = "nio")`：无 webhook 返回 `false`；以 `POST`、`Content-Type: application/json`、`JSON.stringify(notificationPayload(...))`、8 秒超时、`redirect: "error"` 发送。仅当 `response.ok` 时调用 `recordNotificationToDb(tag, title, body)` 并返回 `true`；网络或非 2xx 返回 `false`，异常被捕获为 `false`。通知失败不影响主流程。
- `notifyInBackground`：未配置时直接返回，否则以 `void notify(...)` 异步发送。当前调用方 tag 包括 `checkin`、`vehicle`、`welfare`、`session`；`session` 用于 Docker 会话失效 `蔚来登录需要重新验证` 通知。

## 5. 车况提醒规则（scripts/vehicle-alerts.ts）

### 5.1 配置与阈值

`DEFAULT_VEHICLE_ALERT_CONFIG = { lowSoc: 20, tyreMinBar: 2.2, tyreMaxBar: 3.4, tyreMaxTemp: 75, cooldownMs: 21600000 }`（`21600000 = 6 小时`）。`readVehicleAlertConfig(env = process.env)` 支持：

- `NIO_ALERT_LOW_SOC`：有限数字且 `>= 0` 时覆盖 `lowSoc`，否则回退默认；`0` 表示关闭低电量提醒（评估条件要求 `lowSoc > 0`）。
- `NIO_ALERT_COOLDOWN_MIN`：有限数字且 `> 0` 时覆盖 `cooldownMs = 分钟数 * 60000`，否则回退 6 小时。

### 5.2 规则

输入为车况 payload，取 `payload.data.status`，车辆报警取 `payload.data.alarm`。提醒对象为 `{ key, title, body, cooldownMs, parts }`，`parts` 只有 `guard` 和 `warning` 有：

| key / title | 触发条件 | body 与说明 | cooldownMs |
|---|---|---|---|
| `low_battery` / `车辆电量偏低` | `soc <= lowSoc` 且 `lowSoc > 0` 且 `charge_state !== 1`（充电中不提醒） | `当前电量 <fmtSoc(soc)>%`，若 `remaining_actual_range ?? remaining_range` 存在再追 `，实际续航 <N> km`。`fmtSoc`：整数直接显示，否则一位小数 | 配置 `cooldownMs` |
| `unlocked` / `车辆未上锁` | `vehicle_lock_status === 0` 且 `exterior_status.vehicle_state` 为 `2` 或 `3`，且 7 个门盖键均未出现“非空且不等于 1”的读数，并且从首次读到起连续满 5 分钟 | body `车辆已驻车但尚未上锁，请确认后锁车`。门盖键：`door_ajar_front_left_status`、`door_ajar_front_right_status`、`door_ajar_rear_left_status`、`door_ajar_rear_right_status`、`engine_hood_ajar_status`、`tailgate_ajar_status`、`second_charge_port_ajar_status` | 配置 `cooldownMs` |
| `charge_complete` / `充电完成` | `charge_state === 2` | 有 `soc` 时 `电量已充至 <fmtSoc(soc)>%`，否则 `车辆充电已完成` | `null`（仅在进入状态时触发一次） |
| `tyre` / `胎压异常` | `tyre_status` 存在；四角任一胎压满足 `press > 0 && (press < tyreMinBar || press > tyreMaxBar)`，或胎温 `temp > tyreMaxTemp` | 每个异常项为 `<角标> <press.toFixed(1)> bar` 或 `<角标> <Math.round(temp)>°C`，用 `，` 连接；后缀 `（正常 2.2–3.4 bar，胎温 ≤ 75°C）`（数值随配置） | 配置 `cooldownMs` |
| `guard` / `守卫模式告警` | `offcar_mode_status.defender_mode >= 2` 且 `defender_mode_warn_count > 0` | `这次开启后已告警 <N> 次，录像请在蔚来 APP 查看`；次数增加时再提醒 | `null` |
| `warning` / `车辆报警` | `payload.data.alarm` 里有带文字的报警（`wti_info.app_display`，没有时用 `description`） | 去重后用 `；` 连接；出现新的一条时再提醒 | 24 小时 |

免费换电（`free_swap`，crates/nio-mated/src/free_swaps.rs）不走上表，状态存在数据库：电量 ≤ 40%、近 3 小时开了 100 公里以上、读到的权益还有剩余次数时提醒一次，电量回到 50% 以上（换过电或充过电）后才会再提醒。次数超过 1 小时没有读过的，电量到 45% 就先重读。蔚来拒绝时改为刷新订单，扣掉读到以后的换电；订单也刷新不成功，或最近的换电还不知道用什么抵扣的，就不提醒，1 小时后再试。

免费换电到期前（同一个开关 `free_swap`，crates/nio-mated/src/expiring_swaps.rs）：还有剩余次数、离这一期最后一天还有 3 天或更少（含最后一天当天）时提醒一次，每种权益、每一期各一次。北京时间 9 点后才发，免打扰时段内不发，结束后补发，写当时还剩几天。发之前次数要在 1 小时内读到，读不到就不发，1 小时后再试。有不限次数的免费换电时不提醒。随行程读取每 10 分钟判断一次，车停着也一样。

四角映射：`front_left` 左前、`front_right` 右前、`rear_left` 左后、`rear_right` 右后；字段为 `<corner>_wheel_press_bar` 与 `<corner>_wheel_temp`。胎压 `0` / 缺失不误报。

### 5.3 冷却与状态机（`dispatchVehicleAlerts`）

- 状态文件 `${dataDir}/vehicle-alerts.json`，形状 `{ active: Record<string, boolean>, notifiedAt: Record<string, number>, parts?: Record<string, string[]>, since?: Record<string, number> }`；读取失败回退空状态。
- `parts` 为上次的各条内容，这次多出一条就立即提醒，不等冷却；少了不提醒。这次没有读到 `payload.data.alarm` 时，`warning` 的状态原样保留。
- `unlocked` 先等 5 分钟：还没提醒过时，首次读到的时间记在 `since.unlocked`，满 5 分钟才进入候选；其间锁上、开门或开走就清掉，下次重新算。按程序读取的时间算，不用车况的 `sample_time`（车停止上报后它不再变）。已经提醒过的（`active.unlocked` 为 `true`）不再等，按冷却重复。
- 每次评估：`activeKeys` 为本次候选 key 集合；`notifiedAt` 只保留仍在 `activeKeys` 中的 key。对每个候选：`wasActive = prev.active[key] === true`；`last = prev.notifiedAt[key] ?? 0`；`repeat = cooldownMs !== null && now - last >= cooldownMs`；`due` 条件为 `!wasActive || repeat`。触发时写 `next.notifiedAt[key] = now`。因此条件消失后再次出现会立即提醒（旧的 `notifiedAt` 已随非活跃被丢弃）；`charge_complete` 的 `cooldownMs === null`，同一持续状态只提醒一次，条件消失再出现才再次提醒。
- 状态与上次不同时 `writeJsonAtomic` 落盘（失败仅告警）。对每个 `due` 提醒：调用 `notifyInBackground(title, body, "vehicle")` 并 `appendFetchLog("vehicle", "info", "提醒 · " + title + "：" + body)`（各自捕获异常）；若设置了 `alertHandler`，把本次 `due` 数组交给它（失败告警）。返回 `due` 数组。
- 测试边界见 scripts/external-contract.test.ts 与 scripts/vehicle-alerts.test.ts：`soc=20` 提醒、`21` 不提醒、充电 `charge_state=1` 抑制；胎压 `2.2`/`3.4` 不提醒，`2.19`/`3.41` 提醒，胎温 `75` 不提醒、`76` 提醒；`vehicle_state=2/3` 才触发未锁车；冷却到期或条件重建后重新提醒。

## 6. 请求体截断规则（scripts/fetch-log-detail.ts）

- 内部常量 `MAX_REQUEST_BODY_CHARS = 32_000`。
- `buildApiRequestDetail({ url, method?, body? })` 返回 `{ method, url, body }`：`method = (method ?? "GET").toUpperCase()`；`body` 先做 `trim()`。空字符串 / 缺失 / 全空白 -> `null`；长度 `<= 32_000` 原样保留；长度 `> 32_000` 时返回：
  `${trimmed.slice(0, 32_000)}\n…[Body 已截断，共 ${trimmed.length} 字符]`
  其中字符数按裁剪后的 JS 字符串 `length`（UTF-16 码元）计算，且仅当超过 32,000 才追加后缀，恰好 32,000 不截断。
- 该结构通过 `withApiRequest` 写入车辆、换电、签到等日志明细的 `apiRequest` 字段；`vehicleSuccessDetail` / `vehicleErrorDetail` / `changeSuccessDetail` / `changeErrorDetail` / `checkinSuccessDetail` / `checkinErrorDetail` 均复用同一规则与边界。fixtures 与 scripts/external-contract.test.ts 以 32,000 / 32,001 / 带首尾空白边界固定该行为。

## 7. 夹具与测试

- fixtures/external/notifications.json：8 个 webhook payload 样例（飞书、Lark CN、飞书大小写无关且仅标题、企业微信、钉钉、通用含 body、通用仅标题、`open.larksuite.com` 落入通用格式），以及 `now = 1760000000000`。
- scripts/external-contract.test.ts：断言 `notificationPayload` 与全部夹具一致；断言 `notifyConfigured` 空白规则；断言车况提醒默认配置、环境变量覆盖、四类提醒阈值与冷却；断言 `buildApiRequestDetail` 的 32,000 字符边界与常量。
- 签名与错误分类黄金向量由 scripts/nio-signing.test.ts 维护；车况提醒行为细节由 scripts/vehicle-alerts.test.ts 维护。
- 运行：`node --import tsx --test scripts/external-contract.test.ts scripts/nio-signing.test.ts scripts/vehicle-alerts.test.ts`；根 typecheck 见 `npm run typecheck`。
