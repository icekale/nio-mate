<h1 align="center">NIO Mate</h1>

<p align="center">
  蔚来车辆看板 — 常驻 macOS 菜单栏，在一个本地应用里查看车况、电量、行程、家充与换电记录。
</p>

<p align="center">
  <a href="#首次登录"><b>首次登录</b></a>
  &nbsp;·&nbsp;
  <a href="#功能概览"><b>功能概览</b></a>
  &nbsp;·&nbsp;
  <a href="#开发运行"><b>自行构建</b></a>
</p>

<p align="center">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-Apple%20Silicon-111827">
  <img alt="Version" src="https://img.shields.io/badge/version-2.0.0-16a34a">
  <img alt="Tauri" src="https://img.shields.io/badge/Tauri-2-24C8DB">
  <img alt="React" src="https://img.shields.io/badge/React-19-61DAFB">
</p>

<p align="center">
  <img src="docs/vehicle-hero.png" alt="蔚来车辆看板车况示意图">
</p>

基于 [real3841/NIO-Dash](https://github.com/real3841/NIO-Dash/tree/566879f00479e66b691c6c6d5c74e066f1956651) 开发，后经重构更名 NIO Mate。应用名、配置、账号会话和历史数据均使用自己的目录。首次启动会自动从旧版 `nio-dash-plus` 目录复制配置、会话和历史数据。

## 首次登录

> [!WARNING]
> **macOS 版没有 Apple 开发者签名，也没有经过 Apple 公证。** 下载的 `NIO Mate.app` 第一次打开时会被系统拦截，提示无法验证开发者或文件已损坏。请只使用从本仓库获取的文件，并按下面的方法放行：
>
> 1. 把应用拖到「应用程序」，双击打开一次，看到提示后关闭。
> 2. 打开「系统设置 → 隐私与安全性」，在页面下方点「仍要打开」。
> 3. 如果没有这个按钮，在终端运行 `xattr -dr com.apple.quarantine "/Applications/NIO Mate.app"` 后重新打开。
>
> 在自己电脑上构建的应用和 Docker 版不受影响。

1. 在 Apple Silicon Mac 打开 `NIO Mate.app`（自行构建时在 `release/` 目录）。
2. 进入 **数据同步 → 蔚来账号**，在 App 内直接输入手机号和短信验证码，或使用密码登录；无需弹出蔚来官网窗口。特殊情况下仍可点「改用官网窗口登录」走官网流程。
3. 看板会自动读取车辆。单车账号会自动选车，多车账号可在「蔚来账号」中选择。读取失败时可点「重新读取车辆」。车辆、订单和签到分别使用账号拥有的权限。
4. 进入 **数据同步 → 积分签到** 查看当天状态、调整自动签到或点「立即签到」。只有签到需求的账号也可直接使用此面板。

### 会话续期

应用使用独立的官网浏览器会话，通过应用数据目录中的本地随机密钥（AES-256-GCM，密钥文件仅当前用户可读）加密保存登录信息，不依赖系统钥匙串，因此重新打包或重启应用不会反复弹出钥匙串授权。看板可以查看会话到期时间、最近续期时间和当前状态。重新登录时取消窗口会保留上一次成功的登录。退出登录会删除本地授权和浏览器会话，历史数据留在本机。

应用运行时每分钟检查续期计划，在已知到期时间前 10 分钟访问官网。缺少到期时间时每 6 小时检查一次。接口明确提示会话过期后会尝试获取新凭据，拿到新 Token 才重试原请求一次。并发请求共用一次续期。

中国区官网登录组件的会话 Cookie 有效期为 7 天。服务端可以提前撤销授权。看板只在官网签发新 Token 或延长有效期时记录续期成功。官网要求重新验证时，在「蔚来账号」中点「重新登录」即可。也可点「立即续期」检查当前会话。

### 每日积分签到

新配置默认开启蔚来 App 每日积分签到，按本机时间 09:00 运行。应用留在菜单栏时继续运行，退出后当天晚些时候打开会补签。关闭自动签到并保存后，每日只查状态，仍可手动签到。旧配置缺少 `NIO_CHECKIN_AUTO` 时默认只查询。

看板先查询当天状态，明确未签才提交。提交后以服务端确认结果为准，同一账号的多辆车共享签到记录。失败后按 5、10、20 分钟的间隔重试，当天自动尝试最多 4 次。遇到网络中断时下次先查结果。限时活动有各自的参加条件和签到页面，本版接入的是每日积分活动。

## 功能概览

- **常驻菜单栏。** 快速查看电量、续航和车辆状态，显示字段可自行配置。
- **完整车辆看板。** 卡片支持拖拽、隐藏与恢复，覆盖车门、车窗、轮胎、空调、灯光和软件状态。
- **行程与趋势。** 按天整理行驶路径、日增里程、电量、总里程与家充趋势。
- **统计总览。** 按年或按月查看换电、充电、费用、里程和常去的换电站。
- **家充与服务订单。** 展示家充桩状态、月度充电统计，并在本地持续补全换电与服务订单。
- **自动同步。** 根据行驶、驻车和昼夜状态使用不同拉取间隔，每日签到独立调度。
- **福利任务与盲盒。** 监控签到日历与积分任务，可选自动补签、自动领奖和自动开盲盒。
- **问题可追踪。** 运行日志区分签名、Token 与网络错误，并提供对应处理入口。
- **数据留在本机。** 配置与历史记录保存在本机数据目录，不随安装包上传。

### 车辆看板卡片

电池 · 当日里程 · 最近行程 · 充电详情 · 家充桩 · 车门 · 车窗 · 轮胎 · 软件/GPS · 特殊模式 · 车辆信息 · 行驶/泊车 · 座椅加热 · 连接状态 · 换电券 · 驾享券 · 温度/空调 · 维保 · 灯光 · 钥匙 · 特殊状态 · 行程分享 · 近车控制 · 换电订单 · 低压电瓶 · 设备 · 充电订单 · 远程操作 · 离车换电 · 储物箱 · 冰箱

车况卡片右上角有 `{ }` 按钮，可查看该卡片对应的 RVS 原始 JSON。家充桩卡片里的「站点证书」可点开，查看 `*.nio.com` 证书字段（到期日、签发方、公钥与签名算法）。这是访问家充接口的网站证书，不是充电桩本身的到期日。

### 服务订单卡片（4 张）

订单概览 · 换电统计 · 常用换电站 · 全部订单（可折叠表格）

### 智能拉取

| 数据 | 策略 |
|------|------|
| **车辆** | 默认开启「记录行程」：行驶中每 1 分钟、其他时间每 5 分钟读取一次，约每天 300 次请求。关闭后按配置的行驶、白天（09:00–17:00）和夜间间隔读取，短途行程可能漏记 |
| **换电** | 独立定时，默认 1 天，可选 12 小时或 6 小时；也可手动刷新。查询会按游标翻到最后一页 |
| **签到** | 每天 09:00 检查，支持自动签到、补签和手动签到 |

## 开发运行

在本仓库根目录使用 Node.js 22 和 npm 运行以下命令。

```bash
npm ci
npm run typecheck
npm test
npm run build
node scripts/build-tauri.mjs
cargo run -p nio-mate-desktop
```

在 macOS 构建桌面端：

```bash
cargo build --release -p nio-mated -p nio-mate-desktop
node scripts/bundle-tauri-app.mjs
```

生成 `release/NIO Mate.app`。没有 Apple 开发者证书时使用本机 ad hoc 签名。桌面端由 Tauri 2 壳监督本地 `nio-mated` 服务，登录与续期不再依赖 Electron。

### Docker 多车看板

在仓库根目录使用 Docker Compose 启动单账号多车看板。

```bash
docker compose -f apps/session/compose.yaml up -d --build
```

1. 打开 [本机看板](http://localhost:17861/)，点击「登录蔚来账号」，在本页内嵌的蔚来官方组件中完成短信或密码登录。容器在登录和检查续期时按需运行浏览器，完成后释放。交互式登录限时 5 分钟。
2. 在顶部切换车辆。首次进入默认选择列表中的第一辆车，后续按车辆标识恢复上次选择。切换时重新读取所选车辆，实时车况不可用时尝试小组件接口。多车账号仅显示能确认归属的小组件数据。
3. 点击「刷新车况」重新读取数据。页面标注车辆采样时间，缺少采样时间时显示服务读取时间。展开「车门与车窗」可查看四个位置的明细。缺失的读数显示为「—」。
4. 在「我的账号」查看到期时间和续期计划，或点击「检查续期」。Token 换发和原会话有效期延长分别记录。默认到期前 10 分钟检查，未知到期时间时每 6 小时检查，官网要求重新验证时需手动登录。

服务仅绑定本机回环地址。加密会话和密钥分别存放在 Docker 卷 `session-data`、`session-keys` 中，重建时须保留两个卷。点击「退出登录」删除保存的会话。停止服务可运行 `docker compose -f apps/session/compose.yaml down`。

登录页和看板的设计变量集中在 `apps/web/tokens.css`。车辆配图使用蔚来公开的车型示意图，颜色与配置以实车为准。[官网车型图](https://www.nio.cn/) · [蔚来标志](https://www.nio.cn/cdn-static/mynio/nextjs/images/icons/nio-logo-white.svg) · [ES6 登录页背景](https://cdn-public.nio.com/www-nio-cn/admin-file-upload/2/2026-04-02/3a47c6/top-hero-mobile.jpg)

浏览器沙箱配置来自 [Playwright 1.60.0](https://github.com/microsoft/playwright/blob/v1.60.0/utils/docker/seccomp_profile.json)（Apache-2.0），登录窗口使用 [noVNC](https://github.com/novnc/noVNC/tree/v1.6.0)（MPL-2.0）。

### 本地前端开发

桌面端与 Docker 后端共用 Rust `nio-mated`，内置官网登录与续期由桌面壳/容器提供。NAS 请使用上面的 Docker 方式，Unraid 见 [`deploy/unraid`](deploy/unraid/README.md)。以下步骤仅用于开发前端，在 `deploy/.env` 手动填写接口和 Token。

```bash
npm ci
cp deploy/.env.example deploy/.env
# 编辑 deploy/.env 后启动后台服务
npm run fetch:serve
# 在另一个终端启动前端
npm run dev
```

## 配置

macOS 默认将配置和数据保存在 `~/Library/Application Support/nio-mate/`。实际配置路径可在「数据同步 → 本地文件」查看。

| 相对路径 | 用途 |
|------|------|
| `config.env` | 轮询间隔、签到开关和手动填写的接口配置 |
| `nio-session.enc` | 加密的官网授权、设备标识和车辆选择 |
| `profiles/<账号目录>/` | 账号的签到记录、卡片布局和每辆车各自的数据目录 |
| `data/` | 手动配置模式的历史记录 |

### 手动配置

桌面版优先使用官网登录。退出后会使用配置文件中的手动 Token。已有手工配置可以通过 **数据同步 → 更新 Token** 或对应 API 面板维护。手动填写的 Token 保存在本机配置文件中，过期时需手动更新。

### 车辆 API（RVS）

手动模式可填写完整车辆 URL 与对应的 Token。

| 变量 | 说明 |
|------|------|
| `NIO_VEHICLE_API_URL` | 完整 GET URL |
| `NIO_VEHICLE_ACCESS_TOKEN` | Authorization Token |
| `NIO_VEHICLE_POLL_DRIVING_SEC` | 行驶中间隔（秒，默认 900） |
| `NIO_VEHICLE_POLL_DAY_SEC` | 白天间隔（秒，默认 1800） |
| `NIO_VEHICLE_POLL_NIGHT_SEC` | 夜间间隔（秒，默认 3600） |
| `NIO_DRIVE_TRACKING` | 记录行程（默认 1；设为 0 只用上面的间隔） |

手动模式的 `sign` 过期后需替换 URL。拉取脚本会将 RVS 响应归一化为 `data.status` 结构。

### 换电 / 订单 API

| 变量 | 说明 |
|------|------|
| `NIO_CHANGE_API_URL` | 完整 URL（POST，含 Query Params） |
| `NIO_CHANGE_ACCESS_TOKEN` | Authorization Token |
| `NIO_CHANGE_POLL_INTERVAL` | 拉取间隔（秒，默认 86400） |

### 签到 API

| 变量 | 说明 |
|------|------|
| `NIO_CHECKIN_AUTO` | `1` 自动签到，`0` 或缺省时只查询 |
| `NIO_CHECKIN_RANDOM` | `1` 时每天在 09:00–22:00 之间选一个按日期固定的随机时刻，缺省为固定 09:00 |
| `NIO_RADIO_CHECKIN_AUTO` | `1` 时每天自动完成 NIO Radio 收听签到（接口不校验收听时长），并领取收听日历里已达成未领取的奖励 |
| `NIO_NOTIFY_WEBHOOK` | 可选。签到结果、登录失效时推送到的 Webhook（支持飞书/企业微信/钉钉机器人或任意 JSON POST 地址） |
| `NIO_CHECKIN_API_URL` | 状态查询 GET 地址，可留空使用内置地址 |
| `NIO_CHECKIN_ACCESS_TOKEN` | Token（可留空，沿用车辆 Token） |

连接状态卡片显示 `checked_in`（今日是否签到）与 `continuous_days`（连续签到天数）。

NIO Radio 收听签到与 App 签到在同一次调度里执行。签到本身目前没有积分，只累计连续天数；收听日历出现奖励时自动领取，实物奖品留给 App。

### 福利任务与盲盒

| 变量 | 说明 |
|------|------|
| `NIO_WELFARE_AUTO_COMPENSATE` | `1` 时仅在官方标记可补签时自动补签昨天（会消耗补签卡） |
| `NIO_WELFARE_AUTO_CLAIM` | `1` 时自动领取明确处于「可领取」状态的福利奖励 |
| `NIO_WELFARE_AUTO_CLAIM_CENTER` | `1` 时自动领取任务中心（`resource_id=5`）与已加入社群里「已达成未领取」的奖励；领到的盲盒交给自动开盒 |
| `NIO_WELFARE_AUTO_BROWSE` | `1` 时自动完成浏览类任务：未领取先领取任务，按官方规则等待，再上报浏览事件；奖励仍由领奖开关领取 |
| `NIO_MYSTERY_BOX_AUTO_OPEN` | `1` 时自动打开福利奖励里的盲盒（默认关闭） |
| `NIO_MYSTERY_BOX_CHANNEL` | 指纹渠道：`Android`（默认）或 `iOS`，与生成指纹的浏览器 UA 保持一致 |
| `NIO_MYSTERY_BOX_BLACKBOX` | 可选。固定使用手工填写的同盾 Black-Box（会过期，仅用于没有浏览器的环境排查） |
| `NIO_MYSTERY_BOX_APPVER` / `NIO_MYSTERY_BOX_DEVICE_ID` | 可选。额外附带 App 版本与设备号；H5 流程默认不带 |
| `NIO_CHROMIUM_PATH` | 可选。Docker 里生成指纹用的 Chromium 路径，默认 `/usr/bin/chromium` |
| `NIO_LANDING_BOX_AUTO_OPEN` | `1` 时自动打开活动落地页盲盒（批量接口失败时逐个开） |
| `NIO_GROUP_BOX_AUTO_RECEIVE` / `NIO_GROUP_BOX_LINKS` | `1` 时自动领取群聊盲盒；链接从群聊复制，逗号或换行分隔，也接受 `group_id:instance_id[:plan_id]` |
| `NIO_ACTIVITY_AUTO_CHECKIN` / `NIO_ACTIVITY_IDS` | `1` 时对已报名活动自动签到；`NIO_ACTIVITY_IDS` 填活动集合 id（逗号分隔），留空则自动从活动列表里找线上活动 |

盲盒开盒是独立接口 `POST /moat/2001244/n/a/app/interact/mystery_box/open`，请求头必须带 `Black-Box`（同盾设备指纹）。程序从福利任务里找 `award_type=lottery` 的奖励，用它的 `award_id` 作为 `plan_id`，先读 `plan_info` 确认活动进行中且还有剩余次数，再现场生成指纹开盒：Electron 用隐藏窗口打开活动 H5，Docker 用容器内的 Chromium，两者都加载 `palm.nio.com/static/fm.js` 并以 `window._fmOpt = { partner: "nio", appName: "community-app-h5", fpHost: "https://palm.nio.com" }` 从回调取指纹，每个盲盒换一次新指纹。卡券、积分类奖品随后调用 `mystery_box/receive` 发放；实物（`mall` / `car_mall`）仍需在 App 里填写寄件地址。活动已结束或次数用尽时不会发请求；风控类错误换新指纹重试一次，失败后 6 小时内不再尝试同一活动。接口测绘见 [docs/nio-app-activity-survey.md](docs/nio-app-activity-survey.md)。

每次福利检查还会只读拉取积分余额、连续签到勋章进度，以及任务中心（`resource_id=5`）和已加入社群的任务列表，显示在「自动任务」面板。

浏览类任务的上报规则由官方配置决定（当前是停留 15 秒且滚到结尾），程序按规则等待后再上报，每个任务最多上报两次。群盲盒没有可用的群消息读取接口，所以需要把群聊里的盲盒链接贴进 `NIO_GROUP_BOX_LINKS`。活动报名需要选场次、票种并填写报名表单，可能占名额或付费，不做自动化，只对已报名活动自动签到。

### 菜单栏显示

| 变量 | 说明 |
|------|------|
| `NIO_TRAY_DISPLAY` | 逗号分隔：`soc` `range` `actual_range` `vehicle_state` `mileage` `orders` |

## 看板操作

| 操作 | 说明 |
|------|------|
| 拖拽排序 | 卡片右上角 ⠿ |
| 隐藏卡片 | 卡片右上角眼睛图标 |
| 查看 RVS JSON | 车辆卡片右上角 `{ }` |
| 查看站点证书 | 家充桩卡片「站点证书」 |
| 登录或重新验证 | 数据同步 → 蔚来账号 |
| 手动更新 Token | 数据同步 →「更新 Token」，粘贴 Bearer 或 HAR。车况和换电订单会重拉；HAR 里的家充月统计会写入本地 |
| 批量管理 | 数据同步 → 卡片管理（默认折叠） |
| 恢复默认 | 卡片管理内「恢复默认」 |

布局优先保存在账号目录的 `card-layout.json`。手动模式使用 `config.env` 所在目录，纯 Web 开发时同步写入浏览器 `localStorage` 作为备份。

## 数据文件

| 文件 | 内容 |
|------|------|
| `vehicle.json` | 最新车辆状态 |
| `change.json` | 服务 / 换电订单 |
| `checkin.json` | 签到状态 |
| `history.json` | 位置与电量历史（最多 2000 条） |
| `last-fetch.json` | 车辆拉取元信息 |
| `last-fetch-change.json` | 换电拉取元信息 |
| `last-fetch-checkin.json` | 签到拉取元信息（含 `run_day`） |
| `fetch-log.json` | 运行日志（最多 500 条，重启后保留） |
| `card-layout.json` | 卡片排序与隐藏状态 |
| `power.json` | 家充桩快照与按月的每日电量。来自 HAR 导入，程序不能自行重签家充请求 |
| `journey-history.json` | 最近行程起终点，供每日路径合并 |
| `daily-history.json` | 按天记下的当日里程 |

### 采样说明

- **车况采样时间**：界面显示的 `sample_time` 来自蔚来 API，表示车端上报时刻
- **历史记录**：每次成功拉取车辆后，按 `soc_status.sample_time` 去重写入 `history.json`
- **页面刷新**：看板定时重读本地 JSON；后台按行驶/白天/夜间策略调 API
- **历史趋势**：电量默认近 1 日；日增里程 / 总里程 / 家充默认近 7 或 15 日。家充标题为时长 / 次数 / 电量。点「月」查看整月，并用左右箭头切换有记录的月份

## 项目结构

```
├── src-tauri/          # Tauri 桌面壳（菜单栏、托盘、登录与续期）
├── src/                # React 前端
│   ├── components/     # 看板、设置、拖拽网格
│   ├── hooks/          # 卡片布局
│   └── lib/            # RVS 归一化、签到、存储、配置
├── scripts/            # 拉取服务、签到调度、本地 API、打包
├── deploy/             # Unraid 部署示例、.env 模板
└── release/            # 打包输出（不提交 Git）
```

## 常用命令

| 命令 | 说明 |
|------|------|
| `cargo run -p nio-mate-desktop` | 构建并启动桌面端 |
| `node scripts/bundle-tauri-app.mjs` | 组装 `release/NIO Mate.app` |
| `npm run build` | 仅构建前端 |
| `npm run typecheck` | TypeScript 类型检查 |
| `npm test` | 运行离线测试 |
| `npm run fetch:checkin` | 查询签到状态 |
| `npm run checkin` | 使用手动配置立即完成每日积分签到 |
| `npm run fetch` | 手动拉取车辆 + 换电 |
| `npm run fetch:watch` | CLI 后台定时拉取 |
| `npm run serve:api` | 仅 API 服务 |

## 参考项目

- 车辆数据格式与错误分类参考 [genelee26/ha-nio](https://github.com/genelee26/ha-nio)。
- 车辆列表与只读车况请求参考 [geek981108/hang_nio_to_death](https://github.com/geek981108/hang_nio_to_death)。
- 官网会话与签到响应参考 [daeryou1/nio-checkin-generic](https://github.com/daeryou1/nio-checkin-generic) 和 [xubeihua/nio-loon-sign](https://github.com/xubeihua/nio-loon-sign)。

## 更新日志

### v2.0.0

- **macOS 状态栏看板**：点击菜单栏图标弹出 macOS 风格面板，展示车况、电量、续航、签到、福利任务、自动拉取倒计时和最近同步日志，并支持立即刷新、立即签到、立即检查和多车切换；右键仍保留原生菜单。
- **本地会话加密**：登录会话改用应用数据目录中的本地随机密钥（AES-256-GCM）加密保存，不再依赖 macOS 钥匙串，重新打包或重启不再反复弹出授权窗口。
- **稳定本地签名**：本地 ad-hoc 签名固定指定要求与标识，后续构建可沿用系统授权。
- **与 Docker 版功能对齐**：接入福利任务自动补签、领奖、任务中心与社群领奖、自动浏览、盲盒与落地页开盒、群聊盲盒、活动签到和 NIO Radio 自动签到。

### v1.11.2

- 实时车况服务用 HTTP 200 返回未登录业务码时，继续查询所选车辆的小组件车况。明确提示 Token 过期时仍执行续期流程。

### v1.11.1

- 车辆列表已加载、实时车况单独拒绝授权时，自动查询已选车辆的小组件车况。可用数据取决于该账号在小组件接口的权限。
- 保留车况接口的 HTTP 状态和业务错误码，避免误报整个账号已失效。

### v1.11.0

- 桌面端内置蔚来官网登录、会话检查与续期、多车选择和独立数据目录。
- 增加每日积分签到提交、结果确认和失败重试。
- 首次启动可直接进入账号设置，构建时排除本机历史数据。


### v1.10.0

- **调整界面**：新增跟随系统深浅色的第三套主界面，重点信息、分类状态与同步入口集中展示
- **本机车辆照片**：可为五个角度选择本机图片；照片仅保存在本机数据目录，不进入安装包或仓库
- **拖动切换角度**：车辆照片支持左右拖动和方向键切换，缺少的角度会自动跳过
- **可靠性**：超大图片上传返回明确错误，抠图缓存限制为五项并自动清理失败项
- **README**：重新整理下载入口、产品简介与功能概览

### v1.9.9

- **车况示意图**：车头朝左放在中间，家充桩移到右侧；靠右的悬停提示向左展开，不再被裁掉

### v1.9.8

- **车况示意图**：座舱提示改到图内左上角，不再挡住下面的卡片

### v1.9.7

- **界面**：数据同步里可在老界面和新界面之间切换。新界面跟随系统深浅色，顶部有车况示意图

### v1.9.6

- **更新 Token**：选中失效的接口，完整地址在上，Bearer Token 在下

### v1.9.5

- **日增里程**：标题和累计按一位小数显示，不再出现一长串小数

### v1.9.4

- **家充图**：标题改为时长 / 次数 / 电量，并保留累计
- **按月查看**：点「月」显示整月，左右箭头切换有充电记录的月份

### v1.9.2

- **家充统计**：历史趋势第四张图，和电量、里程同一套日期范围与缩放，按天画充入电量
- **家充桩卡片**：展示桩状态、预约和上次充电。站点证书可点开查看 JSON
- **更新 Token**：粘贴 Bearer 或 HAR 后刷新车况与换电订单；HAR 中的家充月统计写入 `power.json`
- **换电订单**：默认走服务订单接口并翻到最后一页。默认定时 1 天，可选 12 小时、6 小时

### v1.7.0

- **错误分类**：车辆/换电拉取区分 sign 过期与 Token 失效，设置页与状态徽章给出针对性修复提示
- **坐标修正**：GCJ-02 → WGS-84，地图轨迹、OSM 链接与逆地理编码与 OpenStreetMap 对齐
- **抓包检查**：保存车辆 URL 时校验 `field=` 完整性，缺失关键字段时警告
- **订单账本**：换电订单按 `orderNo` 持久化账本，50 条/页分页回填历史，完成后稳态拉最近 10 条 upsert

### v1.6.0

- **拉取间隔**：与「数据同步」配置严格一致；行驶中不论几点均用行驶间隔，非行驶按白天/夜间；修改间隔即时生效
- **可靠性**：车辆拉取全局锁防并发写 history；refresh 并发 guard；history.json 校验；fallback 数据顶部警告
- **API 状态**：配置检测与 fetch 脚本对齐（widget / legacy URL / 签到 Token）；签到独立同步时间
- **每日路径**：跨午夜自动切今天；路径简化与 marker key 修复
- **其他**：卡片布局 hydrate 竞态修复；启动时避免重复 API 拉取；`refresh("all")` 签到去重

### v1.5.1

- **数据同步**：车辆 / 换电 / 签到 API 标题旁显示 ✓ / ✕ 状态（依据最近拉取结果）
- **每日行驶路径**：修复折叠面板内地图底图不加载；轨迹方向箭头与起点→终点标注

### v1.5.0

- **每日行驶路径修复**：统一使用 `history.json` 真实采样；过滤无效 GPS；位置时间戳与当前位置标记对齐
- 移除模拟历史数据；服务端 `history.json` 为空时显示「暂无数据」
- 前端 JSON 轮询间隔随行驶/白天/夜间策略动态调整；定时器仅读本地 JSON，不再重复触发 API
- 切回窗口时 5 分钟内不重复拉 API；逆地理编码结果缓存
- 趋势图降采样（最多 180 点/图）；卡片组件 memo 优化
- JSON 原子写入；Vite / NAS nginx 补全 `/api/fetch-log`、`/api/card-layout` 代理
- 开发：`npm run typecheck`；`NIO_DEVTOOLS=1` 才自动打开 DevTools

### v1.4.0

- **历史趋势**：三张图 — 电量（近 1 / 3 日）、**日增里程**（近 7 / 15 日）、总里程（近 7 / 15 日）
- 日增里程按自然日汇总里程表增量，折线展示每日行驶距离
- 图表支持起止日期、缩放与平移；电量 Y 轴固定 10% 刻度
- 修复充电功率显示（API 单位为 W，界面换算为 kW）
- 历史记录上限提升至 2000 条

### v1.3.0

- **运行日志**：数据同步 →「运行日志」，查看车辆/换电/签到拉取记录
- 展示 **API 请求**（完整 URL / Body）、**拉取详情**、**完整 API 响应**（可折叠）
- 失败时显示原因与修复建议；换电订单摘要使用正确字段（站点、状态名）
- 日志持久化到 `fetch-log.json`，最多保留 500 条；弹窗内独立滚动列表
- 打开日志时锁定背景滚动，避免看板跟着滑动

### v1.2.0

- 历史趋势：电量 / 续航 / 里程支持近 **1 / 3 / 5 / 7 日**切换，显示时段统计
- 签到：9 点后仍为未签到时 **每 5 分钟重试**；车辆刷新时顺带更新签到状态
- 车辆数据：API 失败时不再覆盖 `vehicle.json`；前端校验 `data.status`，避免看板白屏
- 修复 Electron 打包后 `import.meta` CLI 误触发警告（`cli-main.ts`）

### v1.1.0

- 26 张车辆状态卡片，支持拖拽、隐藏、RVS JSON 查看
- 服务订单卡片与可折叠订单表格
- 签到 API：每天 9:00 拉取，9 点后首开补拉
- 卡片管理 / 菜单栏设置 / API 配置三列布局，默认折叠
- RVS 响应自动归一化，兼容新接口字段布局
- 移除未使用的 `VehicleMap`、`AlertPanel` 组件

### v1.0.0

- 初始版本：菜单栏、车辆看板、换电订单、Electron 打包

## 免责声明

本项目为个人学习与交流用途，与蔚来（NIO）官方无关。请使用自己的账号 Token，勿将 `config.env` 或含 Token 的文件上传到公开仓库。

## License

本项目以 **GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later)** 发布，详见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。基于 [real3841/NIO-Dash](https://github.com/real3841/NIO-Dash) 的 MIT 许可部分保留原版权与许可声明。

本项目独立开发，与蔚来（NIO）、Tesla, Inc. 及 TeslaMate 项目均无关联。


### Docker 局域网访问保护

默认只绑定 `127.0.0.1:17861`。如需在局域网访问，把 `apps/session/compose.yaml` 的端口改为 `"0.0.0.0:17861:17861"`，并在 `.env` 设置 `NIO_WEB_PASSWORD`（建议同时放在 HTTPS 反向代理后）。未设置密码时不会改变本机访问行为；设置后所有页面和接口都需要先输入访问密码，会话以 HttpOnly Cookie 保存 30 天。
