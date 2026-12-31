# 会话与本地加密格式契约

> 基线：`main @ 64537d9`（Phase 1 契约冻结）。来源实现：scripts/local-crypto.ts、scripts/nio-session.ts、apps/session/storage.ts、apps/session/account.ts、apps/session/server.ts、electron/nio-account.ts、electron/main.ts、scripts/atomic-write.ts。
> 固定向量与行为矩阵：fixtures/session/vectors.json；对应测试：scripts/session-vectors.test.ts、scripts/local-crypto.test.ts、scripts/nio-session.test.ts、apps/session/account.test.ts。
>
> 注：文中引用的 `electron/` 源码已在 Phase 6 删除，最后一版见提交 `980a3fb`；本文保留作行为基线。

## 1. 总览

本契约冻结桌面（Electron）与 Docker 会话服务两套本地会话存储格式、密钥管理、Cookie 解析与网页访问 Cookie。两套 envelope 均为 AES-256-GCM、无 AAD、12 字节 IV、16 字节 tag、32 字节 key，差异只在包装方式与密钥编码：

| 项目 | Electron / 桌面 | Docker / 会话服务 |
|---|---|---|
| 会话文件 | `userData/nio-session.enc`（UTF-8 JSON 文本） | `/data/session.enc`（原始二进制） |
| 密钥文件 | `userData/session.key`（base64 文本，trim 后解码 32 字节） | `/keys/session.key`（原始 32 字节） |
| 密文包装 | JSON v2 envelope `{v:2,alg:"aes-256-gcm",iv,tag,data}` | `iv(12) \| tag(16) \| ciphertext` |
| 字段编码 | `iv` / `tag` / `data` 为标准 Base64 | 无编码；直接按字节切片 |
| 明文内容 | `JSON.stringify(SavedLogin)` | `JSON.stringify(SavedAccount)` |
| 算法参数 | AES-256-GCM，无 AAD | AES-256-GCM，无 AAD |
| 实现位置 | scripts/local-crypto.ts、electron/nio-account.ts | apps/session/storage.ts、apps/session/server.ts |

两者格式不互相迁移；任一实现读取时必须保持原格式写回，不得静默转换为另一格式。所有固定向量使用同一把 32 字节 key：

- base64：`AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=`
- hex：`000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`

## 2. Electron JSON v2 envelope

实现：scripts/local-crypto.ts。

### 2.1 密钥

`loadOrCreateLocalKey(userData)` 读取 `session.key`（`SESSION_KEY_FILE`）：按 UTF-8 读出并 `.trim()`，再按 Base64 解码；仅当解码长度为 32 字节时复用，并尝试 `chmod 0o600`（失败忽略）。否则生成 `crypto.randomBytes(32)`，写入 `key.toString("base64")`，创建目录后以 `mode: 0o600` 写入并再次尝试 `chmod 0o600`。

### 2.2 加密与解密

- `encryptLocal(plain, key)`：`key.length !== 32` 时抛出 `本地密钥长度无效`。每次调用生成随机 12 字节 IV，AES-256-GCM 加密 UTF-8 明文，返回 `JSON.stringify({v:2, alg:"aes-256-gcm", iv, tag, data})`，三个字段均为标准 Base64。
- `decryptLocal(payload, key)`：任何异常或校验失败都返回 `null`，不抛错。依次要求：JSON 可解析；`v === 2`；`alg === "aes-256-gcm"`；`iv`、`tag`、`data` 均为字符串；随后解密并返回 UTF-8 明文。`createDecipheriv` 遇到错误 key 长度会抛错并被捕获为 `null`。
- `isLegacySessionPayload(payload)`：无法 JSON 解析，或解析结果不满足 `v === 2 && alg === "aes-256-gcm"` 时返回 `true`。旧版 safeStorage / 钥匙串密文据此识别；文件保留，不自动迁移。

### 2.3 固定向量

fixtures/session/vectors.json `electron.vector`：

| 字段 | 值 |
|---|---|
| `iv`（base64 / hex） | `obLD1OX2BxgpOktc` / `a1b2c3d4e5f60718293a4b5c` |
| `tag`（base64 / hex） | `ia22qntNI+nfQUB7atl3GA==` / `89adb6aa7b4d23e9df41407b6ad97718` |
| `data`（base64 / hex） | `eQQVlvRXCeqOJ0/jVQAzcuqvzLVHJmbhmEgwtzny1gUAnuCgEH0rWVI2Nz7Z8f/HV4HUDwwtjfDjnpLOWYGWey44M9kmc74JD2F6ry/BDE/lE7xuoxN9ErI21g==` / `79041596f45709ea8e274fe355003372eaafccb5472666e1984830b739f2d605009ee0a0107d2b595236373ed9f1ffc75781d40f0c2d8df0e39e92ce5981967b2e3833d92673be090f617aaf2fc10c4fe513bc6ea3137d12b236d6` |
| 预期明文 | `{"token":"vector-token-0123456789","profile":"profile-vector","vehicleId":"vehicle-vector"}` |

测试同时用 `node:crypto` 做固定 IV 加密，断言重新生成的 `tag` / `data` 与向量一致，并断言 `decryptLocal` 接受该 envelope。

## 3. Docker 原始二进制格式

实现：apps/session/storage.ts#AccountStore；服务入口 apps/session/server.ts 使用固定路径 `/data/session.enc` 与 `/keys/session.key`。

- 密钥文件是原始 32 字节，不做 Base64 或 trim。`new AccountStore(file, keyFile)`：仅当 keyFile 与会话文件都不存在时，以 `flag: 'wx'`、`mode: 0o600` 写入 `randomBytes(32)`；随后读取 keyFile，长度不是 32 字节时抛出 `无效的会话密钥`。密钥缺失但已有密文时读取抛错（ENOENT），不会重建。
- `read()`：会话文件不存在返回 `null`；否则读取整个文件，按 `body.subarray(0, 12)` 取 IV、`body.subarray(12, 28)` 取 tag、`body.subarray(28)` 取密文，AES-256-GCM 解密后 `JSON.parse` 为 `SavedAccount`。认证失败、长度不足或 JSON 损坏直接抛错，不返回 `null`。
- `write(account)`：`account === null` 时 `rmSync(file, {force:true})` 删除会话文件；否则生成随机 12 字节 IV，加密 `JSON.stringify(account)`，把 `iv | tag | ciphertext` 写入 `file + '.tmp'`（`mode: 0o600`、`flush: true`），再 `renameSync` 覆盖目标文件。

fixtures/session/vectors.json `docker.vector`：

| 字段 | 值 |
|---|---|
| `iv`（base64 / hex） | `obLD1OX2BxgpOktc` / `a1b2c3d4e5f60718293a4b5c` |
| `tag`（base64 / hex） | `9Bop4k3a//6eo3NQTtFhHA==` / `f41a29e24ddafffe9ea373504ed1611c` |
| `ciphertext`（base64 / hex） | `eQQRi/BQAuqOJ13pVR85cuqtxr1WJznzhVhtoTb1nA==` / `7904118bf05002ea8e275de9551f3972eaadc6bd562739f385586da136f59c` |
| 预期明文 | `{"probe":"docker-vector","n":1}` |
| 完整 `raw`（base64 / hex） | `obLD1OX2BxgpOktc9Bop4k3a//6eo3NQTtFhHHkEEYvwUALqjidd6VUfOXLqrca9Vic584VYbaE29Zw=` / `a1b2c3d4e5f60718293a4b5cf41a29e24ddafffe9ea373504ed1611c7904118bf05002ea8e275de9551f3972eaadc6bd562739f385586da136f59c` |

测试既手工按 `AccountStore.read` 的切片方式解密，也把 raw 与 key 写入临时文件后直接调用 `AccountStore.read()` 断言解析结果。

## 4. 密钥缺失 / 损坏行为矩阵

目标行为与当前实现（`keyMatrix` 同步记录在 fixtures/session/vectors.json）：

| 密文状态 | 密钥状态 | 目标行为（冻结） | 当前 Electron | 当前 Docker AccountStore |
|---|---|---|---|---|
| 无 | 缺失 | 生成 32 字节随机 key，文件 0600 | 生成，key 文件为 base64 文本、0600 | 生成，写入原始 32 字节、`wx`、0600 |
| 有 | 缺失 | **报错**；不得创建、重建或覆盖 key，保留密文 | `loadOrCreateLocalKey` **静默生成新 key 并覆盖**；随后 `decryptLocal` 失败，界面提示重新登录 | `readFileSync(keyFile)` 抛 ENOENT；不覆盖 key 或密文 |
| 有 | 损坏 / 长度不对 | **报错**；保留已有 key 文件与密文 | `loadOrCreateLocalKey` 因解码长度不是 32 而**静默生成新 key 并覆盖**；`decryptLocal` 失败 | key 长度不是 32 抛 `无效的会话密钥`；不覆盖 key 或密文 |
| 无 | 有效 | 复用 key | 复用并尝试 `chmod 0o600` | 复用 |
| 有 | 有效 | 正常解密；认证失败或明文损坏时报错，不得重建 key 或覆盖密文 | 成功返回明文；失败返回 `null` 并提示重新登录 | 成功返回 `SavedAccount`；失败抛错 |

**有意变更说明**：上表中“有密文但 key 缺失或损坏”一行，目标行为相对当前桌面 `scripts/local-crypto.ts#loadOrCreateLocalKey` 是有意的行为变更。当前桌面会静默重建 key 覆盖旧值，导致已有会话不可恢复；目标实现（如 Rust/Tauri 阶段）必须先检测“密文存在且 key 不可用”并报错，不能创建或覆盖 key。本阶段不修改生产代码，仅冻结契约与夹具。已有 Electron 安装遇到该情形时的恢复路径：从备份恢复正确的 `session.key`；或通过登出路径删除 `nio-session.enc`（`save(null)` 调用 `rmSync`），使“无密文”后再重新登录生成新 key。

Base64 / hex 宽松规则现状：Electron 的 `session.key` 先 `trim()` 再交 Node Base64 解码（Node 的 Base64 解码对空白和非法字符较宽松），只检查解码后长度是否为 32；envelope 字段直接用 `Buffer.from(value, "base64")`，非法内容通常在 GCM 校验或解密阶段失败并返回 `null`。Docker 侧不做任何文本解码，长度必须严格为 32 字节；重实现时应拒绝非法 Base64 / 非 32 字节 key，而不是猜测修复。

## 5. 权限、原子写与迁移顺序

- **权限**：目标为目录 `0700`、文件 `0600`。Docker 服务在 apps/session/server.ts 顶部执行 `process.umask(0o077)`，AccountStore 的 key 与密文临时文件都显式 `mode: 0o600`。当前 Electron 在 scripts/local-crypto.ts 中只显式保证 `session.key` 为 `0600`；`electron/nio-account.ts` 用 `writeFileAtomic` 写 `nio-session.enc`，该 helper 未显式设置 `0600`，`loadOrCreateLocalKey` 创建目录时也未设置 `0700`。这两点属于目标新增要求（见 docs/rust-tauri-migration-plan.md §4.5）。
- **原子写**：Electron 的 `writeFileAtomic`（scripts/atomic-write.ts）先写 `${filePath}.${process.pid}.${Date.now()}.tmp`，再 `renameSync` 覆盖目标；无 fsync、无显式 mode。Docker AccountStore 写 `file + '.tmp'` 后 `renameSync`，临时文件带 `flush: true`（fsync）。写 key 使用 `wx` 防止并发覆盖已有 key。
- **迁移顺序**：任何核心进程加载 session.key 之前，必须先完成数据与 key 迁移。桌面迁移在 electron/main.ts#getUserPaths 中、返回路径前调用 `migrateLegacyUserData(userData)`；`installAccount` 随后才读取 `nio-session.enc` 并调用 `loadOrCreateLocalKey`。迁移源为 `path.dirname(userData)/nio-dash-plus`，目标为当前 `userData`；`NIO_SKIP_LEGACY_MIGRATION=1` 时跳过；旧目录不存在、或目标已有 `config.env` 时跳过；仅复制目标缺失的条目，列表为 `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data`、`profiles`。桌面与 Docker 的会话格式不同，不跨端迁移。

## 6. 登录数据与形状

来源：scripts/nio-session.ts、src/lib/nio-account.ts、apps/session/storage.ts、apps/session/account.ts、electron/nio-account.ts。

```ts
// src/lib/nio-account.ts
interface NioCar { id: string; name: string; model?: string }

// scripts/nio-session.ts
interface WebLogin { token: string; expiresAt: number | null; userId: string; partition?: 0 | 1 }
interface SavedLogin extends WebLogin {
  deviceId: string;
  profile: string;
  cars: NioCar[];
  vehicleId: string | null;
  lastRenewedAt: number | null;
}

// apps/session/storage.ts
type SiteState = Awaited<ReturnType<BrowserContext['storageState']>>;
interface SiteLogin { login: WebLogin; state: SiteState }
interface SavedAccount {
  login: SavedLogin;
  state: SiteState;
  checkedAt: number | null;
  rotatedAt: number | null;
  extendedAt: number | null;
  nextAt: number;
  result: 'initial' | 'rotated' | 'extended' | 'unchanged' | 'retry' | 'reauth';
}
```

- `NioSession.connect(login)`：`deviceId = randomUUID().replaceAll("-", "")`（32 位小写 hex）；`profile = login.userId ? sha256(login.userId).hex.slice(0, 24) : randomUUID()`；初始 `cars: []`、`vehicleId: null`、`lastRenewedAt: null`。同一账号（`login.userId` 非空时按 userId 比较，否则按 token 比较）保留之前的 `cars`、`vehicleId` 等字段，否则重置。`connect`、`setCars` 写入时会持久化 `SavedLogin`。
- `profile` 长度为 24 位小写 hex；fixtures/session/vectors.json `profile.cases` 固定了 `user-1 -> c6c289e49e9c05b214586038`、`fixture-user-42 -> 564662667b7ce15b91f7dbc6`。空 `userId` 时使用 `randomUUID()`，不哈希空字符串。
- `vehicleKey(login, id)` 定义于 apps/session/account.ts：`sha256(login.profile + ":" + id).hex.slice(0, 24)`，固定向量见 `vehicleKey.cases`（如 `c6c289e49e9c05b214586038` + `vehicle-1` -> `55a9ba452fda01959a6639e7`）。`garage(login)` 只暴露 `{ key: vehicleKey(login, id), name, model, selected: id === login.vehicleId }`；原始车辆 ID 不跨本地 API。无选中车辆时 `workspaceKey` 使用 `vehicleKey(login, login.vehicleId ?? 'account')`。
- `SiteState` 是 Playwright `storageState` 形状，至少包含 `cookies` 与 `origins` 数组（Docker 浏览器 worker 会原样写入与读回）。
- `SavedAccount.result` 语义：`initial` 首次确认；`rotated` token 变化；`extended` 仅有效期延长；`unchanged`；`retry` 本次验证/续期失败待重试；`reauth` 需要重新登录。`nextAt` 为 `now + 360 分钟`；`expiresAt` 更早到来时取 `expiresAt`。到了 `expiresAt` 只会再向蔚来确认一次并清除该日期，被拒绝才变为 `reauth`。`signedIn` 生成 `result: 'initial'` 且 `checkedAt`、`rotatedAt`、`extendedAt` 均为 `null`。
- `login-device.json`（electron/nio-account.ts#deviceIdentity）：`{ "deviceId": "<4位>-<23位>", "terminal": "{\"name\":\"otherH5\",\"model\":\"other\"}" }`。`deviceId` 两段字符均从 `abcdefghijklmnopqrstuvwxyz0123456789` 随机选取（4 + `-` + 23）；`terminal` 是 JSON **字符串**而不是对象。读取时仅当 `deviceId` 与 `terminal` 同时为真才复用；否则重新生成并尽力 `writeFileAtomic`，写失败只影响本次使用。夹具 `shapes.loginDevice` 给出合法样例。

## 7. parseWebLogin 与官网 Cookie

来源：scripts/nio-session.ts#parseWebLogin、electron/nio-account.ts#readLogin / #seedSiteCookie。

### 7.1 Cookie 过滤与输入

- 桌面登录/续期只接受官网写入的 `nio-account-info` Cookie（常量 `COOKIE`）；`readLogin` 要求 `cookie.name === "nio-account-info"` 且 `cookie.domain` 去掉前导 `.` 后为 `nio.cn` 或 `www.nio.cn`，以 `parseWebLogin(cookie.value, cookie.expirationDate)` 解析。`cookie.expirationDate` 是 Electron Cookie 的秒级时间。
- `parseWebLogin` 先对入参执行 `decodeURIComponent`，再 `JSON.parse`；URI 解码或 JSON 解析失败返回 `null`。因此传入未编码 JSON 时 `%` 会触发解码异常，合法 Cookie 值应为 `encodeURIComponent(JSON.stringify(...))` 后的文本。
- 桌面写入/注入的 `nio-account-info`（`seedSiteCookie`）：`url: "https://www.nio.cn/"`、`domain: ".nio.cn"`、`path: "/"`、`secure: true`、`sameSite: "lax"`，值为 `encodeURIComponent(JSON.stringify({ token, token_type: tokenType ?? "Bearer", type: "login", brand: "nio", avatar: "", nike_name: "", account_id: userId }))`；`expirationDate` 为 `login.expiresAt` 的秒级值，缺省为当前秒 + 604800。

### 7.2 字段优先级与校验

- Token：`info.access_token ?? info.accessToken ?? info.token`。`??` 只跳过 `null` / `undefined`，空字符串不会跳过去。必须是字符串且匹配 `/^[\w.~+/-]{16,8192}={0,2}$/`，否则返回 `null`。注意 `{16,8192}` 限定主体长度，末尾最多再跟两个 `=`。
- 过期时间初值：`info.expires_at ?? info.expire_time ?? info.expiresAt`，经 `epochMs` 归一：`Number(value)` 必须有限且 `> 0`；小于 `1e11` 视为秒并乘 1000，否则视为毫秒。非法或非正则返回 `null`。
- JWT 覆盖：token 按 `.` 切分恰好 3 段时，对第 2 段做 base64url 解码并 `JSON.parse`，取 `exp` 再经 `epochMs`；结果非 `null` 时覆盖前面的过期时间，失败或缺失则保留原值。JWT `exp` 仅用于安排续期，登录是否有效由蔚来服务端决定。
- Cookie 过期时间取最小值：`end = epochMs(cookieExpiry)`；当 `end` 有效且（`expiresAt` 为空或 `end < expiresAt`）时使用 `end`。`cookieExpiry` 同样按秒 / 毫秒规则归一；`0`、负数、非数字被忽略。
- 用户标识：`String(info.user_id ?? info.userId ?? info.account_id ?? "")`，字段缺失时为空字符串。
- 返回值固定为 `{ token, expiresAt, userId }`（不设置 `partition`）。全部输入用例冻结在 fixtures/session/vectors.json `parseWebLogin`。

## 8. dash_auth / dash_view 访问 Cookie

来源：apps/session/server.ts。服务端口 17861；启动即 `process.umask(0o077)`。

### 8.1 dash_auth（访问密码）

> 以下是旧版的算法。现在凭据是 `owner.json` 里的随机值；由 `NIO_WEB_PASSWORD` 第一次创建的账户沿用这个算法，直到改密码，见 [ADR 0042](../adr/0042-owner-account.md)。

- 配置：`webPassword = (process.env.NIO_WEB_PASSWORD ?? '').trim()`；`authRequired = Boolean(webPassword)`。密码为空时不校验 `dash_auth`，仅允许 `127.0.0.1:17861` / `localhost:17861` 主机且无跨源请求（见 `localRequest`）。
- 派生：`authToken() = HMAC-SHA256(key = webPassword, message = "nio-mate-web-auth-v1").digest('hex')`，输出 64 位小写 hex。密码改变会立即使旧 Cookie 失效；无服务端注销列表。
- 下发：`POST /auth/login` 校验密码通过后返回 `303`，响应头为精确字符串：
  `Set-Cookie: dash_auth=<authToken()>; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000`
  （`Max-Age=2592000` 即 30 天；未设置 `Secure`、`Domain`）。
- 校验：从 Cookie 头按 `/;\s*/` 拆分，寻找以 `dash_auth=` 开头的片段，取后续字符串与 `authToken()` 做等长 `timingSafeEqual`。失败时：`/api/*` 返回 `401 {error:'unauthorized'}`，其余路径返回登录页。`POST /auth/login` 按 `req.socket.remoteAddress ?? 'unknown'` 统计失败：同一来源（经 Cloudflare Tunnel 时加上 `CF-Connecting-IP`）10 次失败（10 分钟窗口）内返回 `429` 并带 `Retry-After` 秒数；密码成功则清除失败计数；登录请求体上限 4096 字节。
- 固定向量：fixtures/session/vectors.json `dashAuth`：secret `fixture-web-password`、message `nio-mate-web-auth-v1`、HMAC hex `bc328d92754c8d838e30097d1bb006bbb5d0808c126e2d5ad565dc0c9b80378e`。测试用 `node:crypto` 重算并断言 server.ts 中派生与 Cookie 字符串一致。

### 8.2 dash_view（登录发起者）

- `POST /api/login`（需 `Origin` 同源、`x-dash: 1`、`phase === 'idle'` 且 `workspace.busy` 为假）生成 `owner = randomBytes(32).toString('hex')`，随机每次不同，无固定向量；长度 64 位小写 hex（`^[0-9a-f]{64}$`）。
- 下发精确字符串：
  `Set-Cookie: dash_view=<owner>; HttpOnly; SameSite=Strict; Path=/; Max-Age=300`（5 分钟）。
- 校验 `mayView(req)`：存在 `owner`，且 Cookie 头按 `/;\s*/` 拆分后包含完整的 `dash_view=<owner>` 片段。用于 `/api/cancel`、`GET /api/session` 的 `ownLogin` 以及 `/screen` WebSocket 升级；`/screen` 还要求 `phase === 'login'`、同源 Origin、无其他 viewer。`owner` 在本次 `run()` 的 `finally` 中清空，因此 Cookie 即使未到期，登录流程结束后也失效。

## 9. 测试与夹具

- fixtures/session/vectors.json：key（base64 / hex）、Electron envelope 向量、Docker raw 向量、`profile` / `vehicleKey` 派生向量、26 个 `parseWebLogin` 用例、`dashAuth` 向量、`dashView` 与 Cookie 常量、`loginDevice` / `savedLogin` / `savedAccount` 形状样例、`keyMatrix` 行为矩阵与有意变更说明。
- scripts/session-vectors.test.ts：验证上述全部向量与形状、AccountStore 的密钥矩阵 / 0600 / 原子写 / 删除语义、固定 IV 交叉验证、`parseWebLogin` 边界、`dash_auth` 向量以及 Electron 迁移清单与顺序关键点。
- 运行：`node --import tsx --test scripts/session-vectors.test.ts scripts/local-crypto.test.ts scripts/nio-session.test.ts`；根 typecheck 见 `npm run typecheck`。
