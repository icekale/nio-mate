# 文件、目录与备份契约

> 状态：Phase 1 契约冻结（文件布局、逐文件 JSON 契约、`/data/*`、备份包与 SQLite 快照流程）
> 基线：`main @ 64537d9` 加本次作用域规范化改动（`scripts/scope.ts`、`scripts/paths.ts`）
> 权威来源：`scripts/paths.ts`、`scripts/scope.ts`、`scripts/atomic-write.ts`、`scripts/storage-files.ts`、`scripts/sync-public-data.ts`、`scripts/app-server.ts`、`scripts/card-layout-api.ts`、`scripts/stock-watch.ts`、`scripts/vehicle-alerts.ts`、`scripts/auth-slots.ts`、`scripts/vehicle-photos.ts`、`scripts/analytics-store.ts`、`electron/main.ts`、`electron/nio-account.ts`、`apps/session/*`
> 作用域语义见 [scope.md](scope.md)
>
> 注：文中引用的 `electron/` 源码已在 Phase 6 删除，最后一版见提交 `980a3fb`；本文保留作行为基线。

## 1. 基础路径与目录布局

### 1.1 运行形态

| 形态 | 解析函数 / 变量 | 数据目录（base data dir） | 配置与会话 |
|---|---|---|---|
| Electron 桌面 | `electron/main.ts#getUserPaths` | `<userData>/data`，`NIO_DATA_DIR` | `NIO_USER_DATA=<userData>`；`NIO_ENV_FILE=<userData>/config.env`；`dataDir = <userData>/data`；会话 `nio-session.enc`、`session.key`、`login-device.json`、`window-state.json` 在 `<userData>` |
| Docker 会话（当前主形态） | `apps/session/workspace.ts`、`apps/session/server.ts` | 卷 `/data`（`session-data`）；`createAppServices` 收到 `dataDir: '/data/data'` | 卷 `/keys`（`session-keys`）；会话 `/data/session.enc`、密钥 `/keys/session.key`；每个登录 profile 的环境文件 `/data/profiles/<profile>/config.env` |
| Docker legacy fetcher | `deploy/docker-compose.yml`、`deploy/Dockerfile.fetcher` | `NIO_DATA_DIR=/data`，宿主机卷 `./data:/data`；nginx 以只读挂载到 `/usr/share/nginx/data` | `NIO_ENV_FILE=/app/deploy/.env`；无 `/keys` |
| CLI / 开发 | `scripts/paths.ts`、`scripts/env-file.ts` | `NIO_DATA_DIR ?? <projectRoot>/data`，`projectRoot = NIO_PROJECT_ROOT ?? cwd` | `getEnvFilePath() = NIO_ENV_FILE ?? <cwd>/deploy/.env` |

Electron `userData` 以 `app.getPath("userData")` 为准，打包后通常为 `~/Library/Application Support/nio-mate/`（`productName: NIO Mate`；开发与打包名称可能不同，README 以 `nio-mate` 为默认说明）。Docker Unraid / Compose 约定 `appdata/nio-mate/data:/data` 与 `appdata/nio-mate/keys:/keys`。

### 1.2 目录树与作用域

`getDataDir()` 由 `resolveVehicleDataDir(base, activeSession()?.login)` 决定（规则见 [scope.md](scope.md) §2）：

```
<base 父目录>/                      # Electron: <userData>；Docker 会话: /data；CLI: <projectRoot>
  data/                             # 无会话 base data dir；Electron SQLite 位于 <userData>/data/nio-mate.db
  config.env                        # 桌面全局配置；CLI 缺省为 <cwd>/deploy/.env
  settings.env                      # Docker 会话的全局配置
  nio-session.enc                   # Electron 会话密文（Docker: /data/session.enc）
  session.key                       # Electron 密钥（Docker: /keys/session.key）
  login-device.json                 # Electron 设备标识
  window-state.json                 # Electron 窗口位置
  card-layout.json                  # 无会话时的卡片布局（有会话时在 profiles/<profile>/）
  profiles/
    <profile>/
      config.env                    # 旧版 Docker 会话的配置，已搬到 settings.env，留给退回旧版时用
      account.env                   # 这个账号的签到、领奖和开盒开关
      card-layout.json              # getCardLayoutFile(getDataDir())，profile 级、各车共享
      checkin.json                  # 账号级（getAccountDir）
      checkin-history.json
      last-fetch-checkin.json
      welfare.json
      <vehicleId>/                  # 有选中车辆
        vehicle.json
        history.json
        last-fetch.json
        change.json
        last-fetch-change.json
        change-ledger.json
        change-ledger-state.json
        journey.json
        journey-history.json
        daily.json
        daily-history.json
        power.json
        fetch-log.json
        stock-watch.json
        vehicle-alerts.json
        care-alerts.json
        auth-slots.json
        vehicle-photos/<angle>.<png|jpg|webp>
      default/                      # 有 profile 但未选车辆的 canonical 目录
      account/                      # 旧版未选车目录，仅兼容回退（不自动改名、不自动迁移）
```

`<base 父目录>` 以 base data dir 的 `dirname` 计算：Electron 为 `<userData>`，Docker 会话中 `dataDir='/data/data'` 的 `dirname` 为 `/data`，CLI 默认 `<projectRoot>/data` 的 `dirname` 为 `<projectRoot>`。

作用域归属：

- 车辆级：`getDataDir()` 下的文件（上表 `vehicle.json` 至 `auth-slots.json`、`vehicle-photos/`）。
- 账号 / profile 级：`getAccountDir()` 下的 `checkin.json`、`last-fetch-checkin.json`、`checkin-history.json`、`welfare.json`；以及 `getCardLayoutFile(getDataDir()) = dirname(getDataDir())/card-layout.json`（无会话时位于 base data dir 的父目录）。同 profile 多车共享。
- 全局 / 设备级：`config.env`（桌面）或 `settings.env`（Docker）、会话密钥、`window-state.json`、`login-device.json`、SQLite 文件本身。
- SQLite 文件固定为 `<NIO_DATA_DIR>/nio-mate.db`（无 `NIO_DATA_DIR` 时为 `<projectRoot>/data/nio-mate.db`），不随 profile / vehicle 分目录，作用域写在行内（`profile` / `vehicle_id`）。

### 1.3 旧版目录迁移

- Electron 启动 `migrateLegacyUserData(userData)`（`electron/main.ts`）：当同级 `dirname(userData)/nio-dash-plus` 存在且 `<userData>/config.env` 不存在时，按 `LEGACY_USER_DATA_FILES` 复制：`config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data`、`profiles`。逐项复制且不覆盖已存在项，目录用 `fs.cpSync(..., { recursive: true })`；设 `NIO_SKIP_LEGACY_MIGRATION=1` 跳过。
- SQLite 首次打开（`scripts/analytics-store.ts#dbPath`）：若 `nio-mate.db` 不存在而 `nio-dash.db` 存在，复制 `nio-dash.db` 以及存在的 `-wal` / `-shm` 到 `nio-mate.db*`；复制失败不阻塞启动。
- legacy `profiles/<profile>/account` 的兼容读取规则见 [scope.md](scope.md) §4；不自动改名到 `default`。

## 2. 原子写与临时文件

### 2.1 当前规则

`scripts/atomic-write.ts`：

- `writeFileAtomic(filePath, content)`：`mkdirSync(dirname, { recursive: true })` → 写临时文件 `${filePath}.${process.pid}.${Date.now()}.tmp`（UTF-8）→ `fs.renameSync(tmp, filePath)`。
- `writeJsonAtomic(filePath, data, spacing = 2)`：`JSON.stringify(data, null, spacing)` 后走 `writeFileAtomic`；无末尾换行。

使用原子写的 JSON / 文本：`paths.ts` 下由各模块写入的绝大多数快照（`fetch-vehicle`、`fetch-change`、`fetch-checkin`、`fetch-welfare`、`vehicle-extra`、`power-home`、`stock-watch`、`vehicle-alerts`、`auth-slots`、`card-layout`、`fetch-log`、`env-file`、`electron/nio-account.ts` 的会话与设备文件）。`fetch-log` 在内存聚合后 400 ms 防抖写盘（`schedulePersistLogs`）。

例外：

- 备份恢复在 `app-server.ts` 内有自己的 `writeJsonAtomic`：临时文件名 `${file}.${process.pid}.${random}.tmp`，`JSON.stringify(value)`（无缩进），失败时 `unlinkSync` 临时文件，再 `renameSync`；同样没有 `fsync`。
- 车辆照片（`vehicle-photos.ts`）先删除同角度旧文件，再直接 `fs.writeFileSync`，非原子写。
- `window-state.json`（`electron/main.ts#saveWindowState`）500 ms 防抖后直接 `fs.writeFileSync`，非原子写。
- `sanitizeConfigPlaceholders()` 仅在内容变化时直接 `fs.writeFileSync` 覆盖 `config.env`。
- Docker `AccountStore.write`（`apps/session/storage.ts`）使用固定 `session.enc.tmp` + `writeFileSync(..., { mode: 0o600, flush: true })` + `renameSync`；`flush: true` 提供文件 `fsync`，是现有实现中最接近完整持久化的写入。

### 2.2 推荐但尚未实现的加固

迁移计划要求后续（Rust `nio-store` 及 TS 补强）：临时文件写入 → 文件 `fsync` → `rename` → 目录 `fsync`；失败时清理临时文件；密钥与敏感文件采用 `0700` 目录 / `0600` 文件权限。当前 `atomic-write.ts` 只做 tmp + rename，没有 `fsync`、目录同步与失败清理；本文冻结的是现有行为，不把上述加固视为已实现。

## 3. 逐文件契约

### 3.1 车辆级 JSON（`getDataDir()`）

| 文件 | 路径函数 | JSON 形状 | 上限 / 写入要点 |
|---|---|---|---|
| `vehicle.json` | `getVehicleFile()` | 归一化后的 RVS 车辆响应（`normalizeRvsVehiclePayload`，核心为 `data.status`） | 无大小上限；`writeJsonAtomic`；校验 SOC 0–100 且已选车时车辆 ID 必须匹配 |
| `history.json` | `getHistoryFile()` | `VehicleSnapshot[]`：`{ ts, soc, range, actualRange, mileage, lat, lng, insideTemp, outsideTemp, vehicleState? }` | 最多 `HISTORY_MAX_POINTS = 2000`（`src/lib/vehicle.ts`）；按 `ts:round(lat*1e4):round(lng*1e4)` 去重并按时间排序；`writeJsonAtomic` |
| `last-fetch.json` | `getVehicleMetaFile()` | `{ ok, source?: "widget" \| "status", at, error: string\|null, errorKind: string\|null }` | 失败写入不含 `source`；`writeJsonAtomic` |
| `change.json` | `getChangeFile()` | `ChangeResponse`：`{ resultCode, resultDesc, resultData: { data: ServiceOrder[], total: number\|null, hasMore, lastCursorCreateTime?, lastCursorId? }, serviceTime? }` | 由 `change-ledger.json` 经 `ledgerToChangeResponse()` 生成；无显式条数上限；`writeJsonAtomic` |
| `last-fetch-change.json` | `getChangeMetaFile()` | `{ ok, at, error: string\|null, errorKind: string\|null }` | `writeJsonAtomic` |
| `change-ledger.json` | `getChangeLedgerFile()` | `OrderLedger = Record<string, ServiceOrder>`（按键为订单号） | 无显式条数上限；合并去重；`writeJsonAtomic` |
| `change-ledger-state.json` | `getChangeLedgerStateFile()` | `{ backfillComplete: boolean, backfillOffset: number, lastBackfillAt: number\|null }` | 默认 `{ false, 0, null }`；`writeJsonAtomic` |
| `journey.json` | `getJourneyFile()` | `{ ok, error: string\|null, month?: string, journey: Record<string, unknown>\|null, at }` | `writeJsonAtomic` |
| `journey-history.json` | `getJourneyHistoryFile()` | `Array<{ trip_id, start_time, end_time, trip_odometer?, start: { lat, lng, label? }, end: { lat, lng, label? } }>` | 最多 `JOURNEY_HISTORY_MAX = 1000`（`scripts/vehicle-extra.ts`）；按 `trip_id` 去重、按 `start_time` 排序；`writeJsonAtomic` |
| `daily.json` | `getDailyFile()` | `{ ok, error: string\|null, daily_mileage?: number, mileage?: number, activate_days?: number, at }` | `writeJsonAtomic` |
| `daily-history.json` | `getDailyHistoryFile()` | `Record<YYYY-MM-DD, { daily_mileage: number, mileage?: number, at: number }>` | 按自然日覆盖；无显式上限；`writeJsonAtomic` |
| `power.json` | `getPowerFile()` | `PowerFile`：`{ at, capturedAt?, spot?, realtime?, services?: PowerService[], months?: Record<"YYYY-MM", PowerMonth> }`（定义见 `src/lib/power.ts`） | `services` 最多 `MAX_SERVICES = 500`（`scripts/power-home.ts`）；`months` 无显式上限；来自 HAR 导入，`writeJsonAtomic` |
| `fetch-log.json` | `getFetchLogFile()` | `FetchLogEntry[]`：`{ id, at, slot, level, message, detail }`；`slot` 为 `vehicle \| change \| checkin \| stock_watch \| welfare \| system`，`level` 为 `info \| success \| error` | 最多 `MAX_LOGS = 500`；每种 `slot` 只有最新 5 条带 `detail.rawResponse`，更早的去掉并标 `rawDropped: true`；详情脱敏与截断：消息与明细字符串均先经 `sanitizeLogMessage` 脱敏并截断 500 字符（`sanitizeDetailValue` 随后的 2000 字符 slice 实际不会触发）、数组 30、嵌套深度 8；原始响应超过 800,000 字符截断为 `{ _truncated, originalSizeChars, message, preview }`；400 ms 防抖 `writeFileAtomic`（紧凑 JSON） |
| `stock-watch.json` | `getStockWatchFile()`（`scripts/stock-watch.ts`） | `StockWatchState`：`{ items: StockWatchItemSnapshot[], pollSec, cookieConfigured, tokenConfigured }`；item 字段：`id, name, ok, status, label, detectedText, evidence, responseFingerprint, goodsName, at, error, url, alert`；`status` 为 `in_stock \| out_of_stock \| unknown \| error \| disabled` | 目标固定为 `swap`、`drive` 两个（`DEFAULT_TARGETS`），无无限增长；兼容读取旧单商品格式（对象带 `url`）；`writeJsonAtomic` |
| `vehicle-alerts.json` | `path.join(dataDir, "vehicle-alerts.json")`，`dataDir = options.dataDir ?? getDataDir()` | `{ active: Record<string, boolean>, notifiedAt: Record<string, number>, parts?: Record<string, string[]> }` | 告警键 `low_battery`、`unlocked`、`charge_complete`、`tyre`、`guard`、`warning`；状态变化时才写；`writeJsonAtomic` |
| `care-alerts.json` | 车辆目录，`crates/nio-mated/src/care_alerts.rs` | `{ parked: [停车开始时间, 已提醒几轮] \| null, lowVoltageAt: number \| null, insurance: Record<到期日, 提醒过的最少剩余天数> }` | 停得久、低压电瓶、保险到期已经提醒到哪一步；状态变化时才写；每 10 分钟随行程读取判断一次；免打扰时段不判断 |
| `auth-slots.json` | `path.join(getDataDir(), "auth-slots.json")` | `Partial<Record<AuthSlotId, { ok: boolean, kind: "sign" \| "auth" \| "generic" \| null, at: number }>>`；槽位 `widget / status / journey / daily / change / checkin` | 固定 6 槽；`writeJsonAtomic`，写失败不阻塞拉取 |

### 3.2 账号 / profile 级与配置

| 文件 | 路径函数 | 作用域 | JSON / 文本形状 | 上限 / 写入要点 |
|---|---|---|---|---|
| `checkin.json` | `getCheckinFile()`（`getAccountDir()`） | profile | `{ checked_in: boolean, continuous_days: number, run_day: string, source: string, server_time: number, request_id: string\|null }` | `writeJsonAtomic`；`source` 例：`checkin_api`、`checkin_submit`、`vehicle_widget`；`run_day` 为本地日界 `YYYY-MM-DD` |
| `last-fetch-checkin.json` | `getCheckinMetaFile()`（`getAccountDir()`） | profile | 正常：`{ ok: true, run_day, at, source, error: null }`；自动重试：`{ ok: false, run_day, at, attempts, pending, source, nextRetryAt, error }` | 每日最多 4 次自动尝试（`MAX_ATTEMPTS = 4`，`scripts/checkin-schedule.ts`）；`writeJsonAtomic` |
| `checkin-history.json` | `getCheckinHistoryFile()`（`getAccountDir()`） | profile | `Array<{ day: string, checked_in: boolean, continuous_days: number, source: string, at: number }>` | 按 `day` 去重、字典序升序，保留最后 400 条（`slice(-400)`）；`writeJsonAtomic` |
| `welfare-onvo.json` | 账号目录，与 `welfare.json` 同级 | profile | 乐道账号的福利任务，结构同 `welfare.json`，另有 `finished[]`（已结束的任务）和 `daily`（今天的刮卡）；`auto.openedBoxes` 为刮到的卡，`auto.failedOpens.daily` 为当天被拒绝的时间。同一个人的蔚来和乐道账号共用一个目录，所以分开存；没有列入备份，下次检查会重新读取 |
| `welfare-firefly.json` | 账号目录，与 `welfare.json` 同级 | profile | 萤火虫账号的每日签到，结构同 `welfare.json`，只有 `checkin`、`season`（进行中的萤光赛季和任务）和 `auto` 有内容；`auto.failedClaims.checkin` 为上次自动签到没有成功的时间，原因在 `auto.problems.checkin`。没有列入备份，下次检查会重新读取 |
| `welfare.json` | `getWelfareFile()`（`getAccountDir()`） | profile | `{ snapshot: WelfareSnapshot }`；`WelfareSnapshot` 字段：`ok, at, error, checkin, calendar[], tasks[], claimable[], boxes[], center, auto`（定义见 `scripts/nio-welfare.ts`） | `auto.openedBoxes` 最多 50、`auto.receivedGroupBoxes` 最多 100；`auto.pendingPrizes` 是开出来还没领到的奖品：试过的次数 `tries` 和上次的时间 `at`，隔 6 小时再试，满 5 次不再试；`auto.pendingBoxes` 是领到了还没打开的盲盒（`title` 和领到的时间 `at`），打开后或者活动结束后去掉，最多留 7 天；`auto.failedClaims` 除领奖记录外，还有 `benefit:`、`browse:`、`group:`、`activity:`、`landing:` 开头的，以及 `reward-popup`，6 小时内不再试，30 天后去掉，`mall:` 隔 3 小时；`auto.problems` 是这些事和 `auto.failedOpens` 没有成功的原因，等待期间仍写进 `error`，抽奖活动已经结束的记成空文字，只说一次；`auto.browsedTasks` 里 `mall:<日期>` 是当天上报逛商城的次数，其他是上报了蔚来没有算上的次数，次数越多隔得越久（6 小时起，逐次加倍，最久 7 天），算上了就去掉；有一部分没有读到时，那部分保留上次的内容；从来没有读到过时 `at` 为 0；`exchangeCard` 没有读到时为 `null`；读取兼容外层包裹或直接快照；`writeJsonAtomic` |
| `card-layout.json` | `getCardLayoutFile(getDataDir()) = dirname(getDataDir())/card-layout.json` | profile（无会话时 base data dir 的父目录） | 任意非数组 JSON 对象（卡片 id 排序 / 隐藏状态） | PUT 请求体最多 64 KiB（`MAX_LAYOUT_BODY_BYTES = 64 * 1024`，`scripts/card-layout-api.ts`）；GET 文件缺失返回 `{}`；`writeJsonAtomic` |
| `config.env`（桌面）、`settings.env`（Docker） | `NIO_ENV_FILE`，没有时是 `<NIO_DATA_DIR>/settings.env` | 全局 | `KEY=value` 文本，支持单 / 双引号与转义 | 整体原子重写，其他行原样保留；`/api/config` 对敏感值返回遮罩；`settings.env` 第一次启动时从第一个账号的 `config.env` 复制，见 [ADR 0043](../adr/0043-unbind-accounts.md) |
| `notices.json` | Docker 版的 `<NIO_DATA_DIR>/data/notices.json` | 全局 | 与 `desktop-notifications.json` 相同，最近 50 条提醒；`cars` 和 `level` 写明关于哪些车、访客要哪一级才能看 | 没有桌面壳时写入，供 `/api/notifications` 读取 |
| `app-update.json` | `<NIO_DATA_DIR>/app-update.json` | 全局 | `{ checkedAt, release, told }`，上次查到的 GitHub Release；`told` 为已经提醒过的版本 | 可以删除，会重新查询；不进备份包 |
| `auto-backup.json` | `<NIO_DATA_DIR>/auto-backup.json` | 全局 | `{ own, key, folder, webdav, restored }`；`key` 由备份密码算出，用它就能打开备份；`webdav.place` 含 WebDAV 密码 | 权限 0600；不进任何备份；删除后要重新设置 |
| `backup-work/`、`restore/` | `<NIO_DATA_DIR>/` | 全局 | 正在制作的备份；已解开、等下次启动换上的备份，有 `manifest.json` 才算完整 | 用完删除；启动时清理 |
| `before-restore/` | `<NIO_DATA_DIR>/` | 全局 | 上次恢复之前的数据：`files/` 为数据目录里的文件，另有 `session.key`、`config.env` | 保留到下次恢复；不进任何备份 |
| `owner.json` | Docker 版的 `<NIO_DATA_DIR>/owner.json` | 全局 | `{ name, salt, password, token, environment }`，`password` 和 `environment`（上次启动时的 `NIO_WEB_PASSWORD`）是 PBKDF2 散列，`token` 是浏览器保存的凭据 | 权限 0600；读不出时谁也不能登录，设置新的 `NIO_WEB_PASSWORD` 重设；不进任何备份，恢复时留在原处 |
| `visitors.json` | Docker 版的 `<NIO_DATA_DIR>/data/visitors.json` | 全局 | `{ salt, visitors: [{ id, name, level, cars, accounts, password, token }] }`，`password` 是 PBKDF2 散列，`token` 是浏览器保存的凭据 | 权限 0600；读不出时家庭成员不能登录；不进 `/api/backup` 的单车备份，自动备份包含 |
| `server.json` | Mac 版数据目录 | 全局 | `{ url, token }`，所连接的服务器和访问凭据 | 权限 0600；断开时删除；不进备份包 |

### 3.3 Electron / Docker 用户目录文件与非 JSON 文件

| 文件 / 路径 | 位置 | 形状 / 规则 | 备份 / 迁移 |
|---|---|---|---|
| `window-state.json` | Electron `<userData>/window-state.json` | `WindowBounds = { x, y, width, height }`（数字）；读取经 `parseWindowBounds` + `clampWindowBounds`，最小尺寸 960×640、默认 1180×790（`src/lib/window-state.ts`） | 非原子写（500 ms 防抖）；不在 `/api/backup` 白名单；列入 Electron legacy 迁移 |
| `login-device.json` | Electron `<userData>/login-device.json` | `{ deviceId: string, terminal: string }`（`terminal` 为 JSON 字符串） | 缺失时生成；`writeFileAtomic`；列入 legacy 迁移；不在 JSON 备份 |
| `nio-session.enc` | Electron `<userData>/nio-session.enc`；Docker `/data/session.enc` | JSON 信封 `{ v: 2, alg: "aes-256-gcm", iv, tag, data }`（base64），明文为 `SavedLogin` JSON；Docker 为二进制 `iv(12) \| tag(16) \| ciphertext` | 桌面 `writeFileAtomic`，登出时删除；Docker `AccountStore.write` 临时文件 + `flush` + rename，模式 `0600`；不进入 JSON 备份；桌面旧版钥匙串密文保留文件并提示重新登录一次 |
| `session.key` | Electron `<userData>/session.key`；Docker `/keys/session.key` | 桌面：32 字节随机密钥的 base64 文本（`scripts/local-crypto.ts`）；Docker：32 字节原始密钥（`apps/session/storage.ts`） | 桌面 `loadOrCreateLocalKey` 缺失或长度不对时会生成新密钥并覆盖（`0600`）；Docker `AccountStore` 仅在密钥与 `session.enc` 都不存在时创建（`flag: "wx", mode: 0o600`），若密文存在而密钥缺失或长度不是 32 字节则抛错，不静默重建。备份 / 回滚必须与密文成对保存 |
| `app.log`、`crash.log` | `getStorageFilesSnapshot` 按 `NIO_USER_DATA \|\| dirname(dataDir)` 列出 | 仅作为配置类文件展示（`app.log` 应用诊断日志、`crash.log` 崩溃日志（旧））；仓库内未发现写入点 | 不在 `/api/backup`；不算数据文件 |
| `nio-mate.db`（+ `-wal` / `-shm`） | `<NIO_DATA_DIR>/nio-mate.db`（缺省 `<projectRoot>/data/nio-mate.db`） | SQLite（Node 22 `node:sqlite`）；连接 pragma：`journal_mode = WAL`、`synchronous = NORMAL`、`foreign_keys = ON`、`busy_timeout = 5000`；`PRAGMA user_version = 1`；15 张表：`checkin_records`、`orders`、`vehicle_snapshots`、`vehicle_daily`、`notifications`、`positions`、`drives`、`vehicle_states`、`software_updates`、`car_settings`、`global_settings`、`energy_sessions`、`energy_samples`、`geofences`、`energy_backfill_state`（完整定义见 `scripts/analytics-store.ts`） | 全部 `CREATE TABLE IF NOT EXISTS`；`user_version = 1`（幂等 v0 → v1：建表 / 校验 + 版本戳，`> 1` 不降级）；不在 v1 JSON 备份；完整快照流程见 §8 |
| `trip-answers.db`（+ `-wal` / `-shm`） | 与 `nio-mate.db` 同目录 | SQLite，仅 Rust 核心；一张表 `answers`：键为 `profile`、`vehicle_id`、`trip_id`，`answer` 为蔚来 `journey_merge/{id}` 的 `data`（JSON，gzip），另有 `end_at`、`read_at`、`track`（有没有轨迹）、`tries`（连续几次没有轨迹）、`version`（取数程序的版本）。见 ADR 0037 | `0600`；当前车辆的行在 `/api/backup` 的 `database.tables.answers` 里；缺失时重新向蔚来读取，卖掉的车读不回来 |
| `vehicle-photos/<angle>.<ext>` | `<getDataDir()>/vehicle-photos/` | 5 个角度 `side / front45 / rear45 / front / rear`；首字节嗅探 PNG / JPG / WebP；见 §5 | 非原子写；不在任何备份白名单；不在 `/api/storage-files` 已知列表 |
| `*.tmp` | 各原子写目标旁 | 临时文件：`<file>.<pid>.<timestamp>.tmp`（`atomic-write.ts`）、`<file>.<pid>.<random>.tmp`（备份恢复）、`session.enc.tmp`（Docker） | 正常 rename 后消失；异常残留不参与读取（`storage-files.ts` 只扫描 `.json`，不列 `.tmp`），清理责任目前未集中实现 |

SQLite 表作用域回顾：`position` / 车辆日志 / 补能 / 围栏 / 设置（`vehicle_snapshots`、`vehicle_daily`、`positions`、`drives`、`vehicle_states`、`software_updates`、`car_settings`、`energy_sessions`、`energy_samples`、`geofences`、`energy_backfill_state`）按 `(profile, vehicle_id)`；`checkin_records`、`orders` 按 `profile`；`global_settings` 全局；`notifications` 无 `profile` / `vehicle_id` 列。`vehicle_snapshots` 保留策略：最近 7 天全量、7–90 天按自然日保留最新、超过 90 天聚合进 `vehicle_daily` 后清理（`pruneVehicleSnapshots()`）。

## 4. `/data/*`、存储文件面板与 public/data

### 4.1 `app-server.ts` 的 `/data/*`

`app-server.ts` 中 `pathname.startsWith("/data/")` 的请求：

1. `name = pathname.slice("/data/".length).replace(/\.\./g, "")`（仅去除 `..` 子串，不限制扩展名与子目录）。
2. 按文件名映射：
   - `checkin.json` → `getCheckinFile()`（账号级）
   - `last-fetch-checkin.json` → `getCheckinMetaFile()`（账号级）
   - `welfare.json` → `getWelfareFile()`（账号级）
   - 其他 → `path.join(getDataDir(), name)`（车辆级）
3. 设置 `Cache-Control: no-store, no-cache, must-revalidate`，`serveFile()` 成功时按扩展名返回 MIME 并带 `Cross-Origin-Resource-Policy: same-origin`；文件不存在返回 `404 { "ok": false, "error": "not_found" }`。该分支未显式限制 HTTP 方法（实际使用为 GET）。
4. `GET /data/stock-watch.json` 在到达上述分支前由 `handleStockWatchRequest()` 单独处理（`scripts/stock-watch-api.ts`）：读取 `getStockWatchFile()`，不存在返回 404 JSON。

仓库中没有单独的“storage-files 白名单”执行点：`storage-files.ts` 是 `/api/storage-files` 的展示清单；`/data/*` 的实际访问限制来自 Docker `apps/session/workspace.ts` 的 `dataFiles` 集合。

### 4.2 Docker `Workspace` 的 `/data/*` 白名单

`apps/session/workspace.ts` 的 `dataFiles` 只允许以下 15 个路径（路径名字面量，经 app-server 再映射到当前活动作用域的文件）：

`/data/vehicle.json`、`/data/history.json`、`/data/change.json`、`/data/checkin.json`、`/data/checkin-history.json`、`/data/last-fetch.json`、`/data/last-fetch-change.json`、`/data/last-fetch-checkin.json`、`/data/welfare.json`、`/data/daily.json`、`/data/journey.json`、`/data/daily-history.json`、`/data/journey-history.json`、`/data/power.json`、`/data/stock-watch.json`。

`Workspace.serve()` 在 `services` 未启动或 `/data/` 不在该集合时直接返回 404，其他 `/api/*`、`/data/*` 转给同进程 `createAppServices`。Docker 前端还受 `apps/session/server.ts` 的登录态、`x-vehicle` 绑定（`vehicleKey(login, login.vehicleId ?? 'account')`）与 Host / Origin / `sec-fetch-site` 校验约束。注意 `welfare.json`/`checkin.json`/`last-fetch-checkin.json` 在活动会话时由 app-server 映射到 profile 目录，而不是 `/data/data` 下。

### 4.3 `/api/storage-files`（`scripts/storage-files.ts`）

`getStorageFilesSnapshot(dataDir, envFile?)` 返回 `{ ok: true, dataDir, userDataDir, envFile, files }`：

- `envFile` 缺省为 `getEnvFilePath()`；`userDataDir = process.env.NIO_USER_DATA || path.dirname(dataDir)`。
- `knownStorageFiles` 固定 14 项（按路径去重）：
  - `config.env`（`config`）、`app.log`（`config`）、`crash.log`（`config`）、`card-layout.json`（`config`，`getCardLayoutFile(dataDir)`）
  - `vehicle.json`、`history.json`、`last-fetch.json`、`change.json`、`last-fetch-change.json`、`change-ledger.json`、`change-ledger-state.json`、`checkin.json`、`last-fetch-checkin.json`、`fetch-log.json`（均为 `data`）
- `extraDataFiles`：仅扫描 `dataDir` 根目录下以 `.json` 结尾且不在已知路径集合中的文件，标为 `label: "其他数据"`、`kind: "data"`、`id` 为文件名。因此车辆目录里的 `journey*.json`、`daily*.json`、`power.json`、`stock-watch.json`、`vehicle-alerts.json`、`auth-slots.json` 会以“其他数据”出现；`profiles/<profile>/` 下的账号文件（`checkin-history.json`、`welfare.json`）与 `vehicle-photos/` 不会被额外扫描。
- 每项附带 `statEntry`：`exists`、`sizeBytes`、`modifiedAt`（非文件或异常时三者分别为 `false` / `null` / `null`）。`/api/storage-files` 返回 `Cache-Control` no-store。

### 4.4 `public/data` 同步子集（`scripts/sync-public-data.ts`）

- 条件：`NIO_APP_MODE` 为 `"electron"` 或 `"docker"` 时直接 return（由 app-server / session 直接提供实时文件）。
- 源：`getDataDir()`；目标：`getPublicDataDir() = <projectRoot>/public/data`；源目录不存在时跳过。
- 固定复制以下 9 个已存在的文件（不删除目标中多余文件）：`vehicle.json`、`history.json`、`last-fetch.json`、`change.json`、`last-fetch-change.json`、`checkin.json`、`last-fetch-checkin.json`、`journey.json`、`daily.json`。
- 当前实现始终从 `getDataDir()` 取文件；CLI 无会话时它与 `getAccountDir()` 相同，因此 9 个文件语义一致。若 CLI 带活动会话运行，`checkin.json` / `last-fetch-checkin.json` 实际位于 `profiles/<profile>/`，不会从 `getDataDir()` 命中。`public/data` 在 `.gitignore` 中忽略，打包配置 `package.json#build.files` 也排除 `dist/data/**/*`。

## 5. 车辆照片（`scripts/vehicle-photos.ts`）

- 目录：`<dataDir>/vehicle-photos/`，`dataDir` 由 `app-server.ts` 传入 `getDataDir()` → 车辆级。只保存在本机数据目录，不进入仓库、安装包、备份包或 `/api/storage-files`。
- 角度：`PHOTO_ANGLES = ["side", "front45", "rear45", "front", "rear"]`。
- 格式与大小：首字节嗅探 PNG（`0x89504e47`）、JPG（`0xFF 0xD8 0xFF`）、WebP（`RIFF....WEBP`）；单文件上限 `MAX_BYTES = 12 * 1024 * 1024`（12 MB）；落盘文件名 `<angle>.<png|jpg|webp>`。
- 接口：
  - `GET /api/vehicle-photos` → `200 { ok: true, photos: Record<angle, number|null> }`（`number` 为文件 mtime 毫秒取整）。
  - `GET /api/vehicle-photos/<angle>` → 图片字节（对应 `Content-Type`，`Cache-Control: no-store`）；未知角度 `404 unknown_angle`；无照片 `404 not_found`。
  - `PUT /api/vehicle-photos/<angle>` → 声明或实际读取超过 12 MB 返回 `413`（`图片超过 12 MB`）；非 PNG/JPG/WebP 返回 `400`（`只支持 PNG / JPG / WebP`）；成功时先删除同角度旧格式文件，再直接 `writeFileSync` 新文件，返回最新 `photos` 列表。
  - `DELETE /api/vehicle-photos/<angle>` → 删除同角度已有文件（存在旧格式时按 `png/jpg/webp` 查找），返回 `photos`。
  - 其他方法 → `405 method_not_allowed`。
- 写入非原子；备份不含照片；照片目录归属当前 `getDataDir()` 车辆。

## 6. 隐式归属汇总

| 文件 / 目录 | 归属作用域 | 路径来源 | v1 备份 | `/api/storage-files` | `/data/*` |
|---|---|---|---|---|---|
| `card-layout.json` | profile / 账号级（无会话时 base 父目录） | `getCardLayoutFile(getDataDir())` | 是（18 项之一） | 已知清单 | 否（经 `/api/card-layout`） |
| `stock-watch.json` | 车辆级 | `getStockWatchFile()` | 否 | 非已知清单；直接位于 dataDir 时作为“其他数据” | Docker 白名单 + `stock-watch-api.ts` GET |
| `vehicle-alerts.json` | 车辆级 | `path.join(dataDir, "vehicle-alerts.json")` | 否 | 非已知清单；可作“其他数据” | 否（Docker 白名单不含） |
| `care-alerts.json` | 车辆级 | `crates/nio-mated/src/care_alerts.rs` | 否 | 非已知清单；可作“其他数据” | 否 |
| `auth-slots.json` | 车辆级 | `getDataDir()/auth-slots.json` | 否 | 非已知清单；可作“其他数据” | 否（Docker 白名单不含） |
| `vehicle-photos/` | 车辆级 | `getDataDir()/vehicle-photos/` | 否 | 否 | 否（经 `/api/vehicle-photos`） |
| `journey*.json`、`daily*.json`、`power.json` | 车辆级 | `paths.ts` | 是 | 非已知清单；可作“其他数据” | Docker 白名单含对应文件，`/data/*` 可读 |
| `checkin-history.json`、`welfare.json` | profile / 账号级 | `getAccountDir()` | 是 | `welfare`/`checkin-history` 不在已知清单且不在 dataDir 扫描范围 | Docker 白名单含对应名字，由 app-server 映射到 account 文件 |

## 7. 备份包（`/api/backup`）与 D10 裁决

> 现行格式是 v2：在下述 v1 内容之外增加 `database`（含行程原文），老伙伴也能导出和恢复，请求体上限改为 256 MB，导出时不再跳过超过 20 MB 的文件，见 [ADR 0014](../adr/0014-backup-v2-database.md)。

### 7.1 包格式与端点

由 `scripts/app-server.ts` 的 `backupTargets()`、`readBackupBundle()`、`restoreBackupBundle()` 实现：

- 格式：`{ ok: true, format: "nio-mate-backup", version: 1, exportedAt: number, files: Record<string, unknown> }`。`GET /api/backup` 返回该对象；`format` 固定 `"nio-mate-backup"`，`version` 固定 `1`，`exportedAt = Date.now()`。
- `GET /api/backup`：按当前 `activeSession()` 解析 18 个目标；对每个目标，仅当文件存在且大小 `<= 20_000_000` 字节时 `JSON.parse` 读入并加入 `files[name]`；不存在、超过 20,000,000 字节、JSON 解析失败或读取异常均静默跳过。响应 `Cache-Control` no-store。
- `POST /api/backup`：
  - 请求体经 `readBodyLimited(req)` 读取，总上限 `20_000_000` 字节（`UTF-8` 字符串）；超限返回 `400 { ok: false, error: "备份文件过大" }`（注意是 400，不是 413）；JSON 解析失败同样由外层 catch 返回 400。
  - `restoreBackupBundle()`：要求 body 为对象（`null` 拒绝）且 `files` 为非 null、非数组对象；遍历 `files` 的键，只接受 `Object.hasOwn(backupTargets(), name)` 的名称；值必须是 `typeof === "object"` 且非 `null`（数组对一般文件也通过），`fetch-log.json` 额外要求为数组；未知键跳过。每个通过项用 app-server 本地 `writeJsonAtomic` 写回（紧凑 JSON，无缩进），记录 `imported`。
  - 响应：成功 `200 { ok: true, imported: string[] }`，并调用 `notify()` 通知界面刷新；没有任何可导入项时 `400 { ok: false, error: "备份中没有可恢复的数据" }`；其他异常 `400 { ok: false, error: <message> }`。
  - 注意：恢复**不校验**入参的 `format` / `version`（只校验 `files` 与白名单键），也不做字段级 schema 校验；恢复目标随当前活动会话解析，建议在目标会话 / 车辆下恢复，避免误写到现在活动的目录。
- 20MB 边界汇总：GET 是**每个文件** `<= 20_000_000` 字节；POST 是整个请求体 `<= 20_000_000` 字节。

### 7.2 v1 白名单（18 项，按 `backupTargets()` 顺序）

| # | 包内键 | 路径来源 | 作用域 |
|---|---|---|---|
| 1 | `vehicle.json` | `getVehicleFile()` | 车辆 |
| 2 | `history.json` | `getHistoryFile()` | 车辆 |
| 3 | `last-fetch.json` | `getVehicleMetaFile()` | 车辆 |
| 4 | `change.json` | `getChangeFile()` | 车辆 |
| 5 | `last-fetch-change.json` | `getChangeMetaFile()` | 车辆 |
| 6 | `change-ledger.json` | `getChangeLedgerFile()` | 车辆 |
| 7 | `change-ledger-state.json` | `getChangeLedgerStateFile()` | 车辆 |
| 8 | `checkin.json` | `getCheckinFile()` | 账号 / profile |
| 9 | `checkin-history.json` | `getCheckinHistoryFile()` | 账号 / profile |
| 10 | `last-fetch-checkin.json` | `getCheckinMetaFile()` | 账号 / profile |
| 11 | `welfare.json` | `getWelfareFile()` | 账号 / profile |
| 12 | `daily.json` | `getDailyFile()` | 车辆 |
| 13 | `daily-history.json` | `getDailyHistoryFile()` | 车辆 |
| 14 | `journey.json` | `getJourneyFile()` | 车辆 |
| 15 | `journey-history.json` | `getJourneyHistoryFile()` | 车辆 |
| 16 | `power.json` | `getPowerFile()` | 车辆 |
| 17 | `card-layout.json` | `getCardLayoutFile(getDataDir())` | profile / 账号级 |
| 18 | `fetch-log.json` | `getFetchLogFile()` | 车辆 |

不包含（明确不进 v1 JSON 包）：`stock-watch.json`、`vehicle-alerts.json`、`auth-slots.json`、`vehicle-photos/`、`config.env`、`window-state.json`、`login-device.json`、`nio-session.enc`、`session.key`、`nio-mate.db`（及 `-wal` / `-shm`）、`app.log` / `crash.log`、`public/data`。

### 7.3 D10 裁决

**D10（已裁决）：保持备份包 v1 的 18 个 JSON 白名单不变，不把 SQLite（`nio-mate.db`）与会话 / 密钥纳入 JSON 备份包。** 现有 `format: "nio-mate-backup", version: 1` 的 GET / POST 语义、20MB 上限与恢复行为兼容冻结；SQLite 与会话凭据使用独立的全量快照流程（§8）和用户级备份。若未来需要调整白名单，必须递增 `version` 并保留 v1 读取兼容，不得静默改变 v1 含义。

## 8. 完整 SQLite 快照与迁移回滚

### 8.1 为什么单独处理

v1 JSON 备份只覆盖 18 个快照文件，不包含 `<dataDir>/nio-mate.db`（历史与派生表）以及 `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`vehicle-photos/`。升级、schema 变更、TS → Rust 切换或回滚前，必须额外保存完整 SQLite 快照与会话 / 配置副本，并保证同一时间只有一个写者。

### 8.2 SQLite 快照流程

二选一，目标路径放在数据目录之外的新文件，不要覆盖现有库：

1. **`VACUUM INTO`（推荐，在线一致快照）**：
   - 对 `nio-mate.db` 执行 `VACUUM INTO '<backup>/nio-mate-<timestamp>.db'`（SQLite 3.27+；Node 22 `node:sqlite` 可用 `db.exec("VACUUM INTO '...'")`，或使用同版本 `sqlite3` CLI）。
   - 目标文件必须不存在；输出为包含 WAL 已提交状态的单一一致数据库文件，不依赖 `-wal` / `-shm`。
   - 生成后执行 `PRAGMA integrity_check;`（应返回 `ok`）并记录旧二进制版本、时间与来源作用域。
   - 写入期间仍建议避免与迁移 / 切换并行；迁移前应停写者或确认没有长事务修改。
2. **停写者复制三件套**：
   - 停止 Electron / Docker / CLI 等所有写者（等待 `isWriting`、`isFetchRunning().all`、签到 / 福利 / 库存任务结束）。
   - 可选先执行 `PRAGMA wal_checkpoint(TRUNCATE);`，然后把 `nio-mate.db`、`nio-mate.db-wal`、`nio-mate.db-shm`（存在的全部）作为一个集合原样复制到同一备份目录；三者必须来自同一停写时刻，缺一不可。
   - 同一时刻复制 `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`data/` 与 `profiles/`（含 `vehicle-photos/`），以及旧二进制版本号。

### 8.3 回滚步骤（迁移 / 升级后）

1. **停写者并保留现场**：停止新版本所有进程与定时任务，确认无并发写入；把新版本产生的 `nio-mate.db*`、日志与变更后的 JSON 目录另存一份用于排查，不要直接覆盖备份。
2. **恢复 SQLite**：移除或移走现有 `nio-mate.db`、`nio-mate.db-wal`、`nio-mate.db-shm`；把 `VACUUM INTO` 快照复制为 `nio-mate.db`（不需要 `-wal` / `-shm`），或把停写者复制的三件套一起放回原位置（文件时间 / 内容视为同一快照，不允许只放 `.db` 而混用新的 `-wal`）。执行 `PRAGMA integrity_check;` 校验。
3. **恢复 JSON / 配置 / 会话**：用迁移前备份恢复 `data/`、`profiles/`（保留 legacy `account` 或 canonical `default` 的原状，不混用）、`config.env`、`window-state.json`、`login-device.json`；`nio-session.enc` 与 `session.key` 必须成对恢复，避免桌面 `loadOrCreateLocalKey` 在密钥缺失时重建、或 Docker `AccountStore` 因密钥不匹配报错。若只恢复 JSON 备份包，可在旧版本启动后用 `POST /api/backup` 导入（注意 18 项白名单与当前会话作用域）。
4. **恢复旧二进制 / 版本**：切回升级前记录的可执行文件 / 镜像版本（Electron 桌面、Docker 镜像或 TS 服务），按原部署形态启动，确认单写者（不要 TS 与 Rust 或两套容器同时写同一数据目录）。
5. **验证**：检查 `/health`、`/api/storage-files`、`/api/backup` 与关键页面；验证作用域可见性（`local` / `default` / 旧 `account` 目录与 SQLite 行）、登录续期、车况 / 换电 / 签到任务；确认没有遗留迁移标记或不可读的新格式文件后再对外提供服务。
6. **降级兼容要求**：数据库变更只做向后兼容的增量迁移（加表 / 加列，保持旧 TS 可读）；若新版本写入了旧版本无法识别的字段 / 文件，应在回滚说明中明确并要求使用上述备份恢复，而不能仅切换二进制。Tauri → Electron 或 Rust → TS 回滚同样执行本流程，并保留用于验收的“降级后旧数据可见性”测试。

## 9. 验证

- 作用域与 `paths.ts`：`scripts/scope.test.ts`（详情见 [scope.md](scope.md) §7）。
- 相关既有：`scripts/fetch-checkin.test.ts`、`scripts/app-server.test.ts`、`scripts/fetch-vehicle.test.ts`、`scripts/vehicle-photos.test.ts`、`scripts/vehicle-alerts.test.ts`。
- 本次契约验证命令：`node --import tsx --test scripts/scope.test.ts scripts/fetch-checkin.test.ts scripts/app-server.test.ts scripts/fetch-vehicle.test.ts` 与 `npm run typecheck`。
