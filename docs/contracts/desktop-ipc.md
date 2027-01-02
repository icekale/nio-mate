# 桌面 IPC 与窗口行为契约

> 状态：**已冻结（Phase 1）**
> 基线：main @ 64537d9（Electron 35 运行时）
> 冻结对象：`window.nioAccount`、`window.nioTray`、IPC 通道与事件、主窗口、托盘与托盘面板、应用菜单与快捷键、通知与告警、`window-state.json` 多屏行为。
> 主要依据：electron/preload.ts、electron/tray-preload.ts、electron/main.ts、electron/nio-account.ts、electron/tray.ts、electron/status.ts、electron/tray-panel.ts、scripts/tray-panel.ts、scripts/tray-panel.test.ts、src/lib/nio-account.ts、src/lib/tray-bridge.ts、src/lib/tray-panel.ts、src/lib/tray-display.ts、src/lib/window-state.ts、src/lib/window-state.test.ts、src/main.tsx、src/Desktop.tsx、src/TrayPanel.tsx、src/components/NioAccountPanel.tsx、scripts/nio-session.ts、scripts/nio-login.ts、scripts/vehicle-alerts.ts、scripts/notify.ts、scripts/app-server.ts。
> 后续 Tauri 实现必须满足本契约，React 源码保持零 diff（见 §1、§8）。
>
> 注：文中引用的 `electron/` 源码已在 Phase 6 删除，最后一版见提交 `980a3fb`；本文保留作行为基线。

---

## 1. 不变量与 React 零改动规则

1. Electron preload 通过 `contextBridge.exposeInMainWorld` 暴露两个全局对象：
   - 主窗口：`window.nioAccount`（electron/preload.ts 第 24 行），实现 `AccountBridge`；
   - 托盘面板：`window.nioTray`（electron/tray-preload.ts 第 22 行），实现 `TrayBridge`。
2. **同步可用**：`src/main.tsx` 第 7-8 行在 React 模块求值前同步读取 `window.nioAccount`：
   - `const App = window.nioAccount ? lazy(() => import("./Desktop")) : lazy(() => import("./App"));`
   - `if (window.nioAccount) document.documentElement.classList.add("desktop");`
   该判断缺失或异步注入时，应用会错误加载浏览器版 `App`，或 `Desktop.tsx` 第 11 行 `window.nioAccount!` 直接崩溃。
3. 其他同步读取点同样要求桥在首帧脚本之前就绪：`src/Desktop.tsx` 第 11 行、`src/TrayPanel.tsx` 第 12 行 `window.nioTray!`、`src/lib/storage.ts`、`src/lib/card-layout.ts`、`src/App.tsx`。
4. **Tauri 方案**：由 initialization script 在页面脚本执行前同步注入 shim；主窗口顶层 frame 注入 `window.nioAccount`，托盘页面注入 `window.nioTray`；不得注入登录 WebView 或第三方 frame。shim 内部用 Tauri `invoke` / `listen` 转发，但对外方法与回调签名必须与 Electron 完全一致。
5. **任何 `src/` 或 `apps/web/` 的改动都属于例外**：必须单独批准、记录原因并附回归测试；验收时 `git diff <冻结基线> -- src/ apps/web/` 应为空（或仅含已批准 allowlist）。
6. 错误文本约定见 §2.4 与 §3.4。主进程只应抛出面向用户的中文消息，不得把 token、cookie、密码、原始 Vehicle ID、profile 等带入任何错误字符串。UI 清洗在渲染层完成，主进程不依赖 Electron 的包装前缀。

---

## 2. window.nioAccount（主窗口）

### 2.1 类型（src/lib/nio-account.ts）

```ts
export interface NioCar {
  id: string;
  key?: string;                 // 主窗口的请求用它写明 X-Vehicle
  name: string;
  model?: string;
  image?: string;
  paused?: boolean;             // 已暂停自动读取
}

export interface AccountStatus {
  loggedIn: boolean;
  expiresAt: number | null;      // epoch ms
  lastRenewedAt: number | null;  // epoch ms
  message: string;
  cars: NioCar[];
  vehicleId: string | null;
  vehicleError: string;
}

export interface NioCaptcha {
  id: string;
  ticket: string;
  type?: string;
}

export interface NioCodeResult {
  ok: boolean;
  requireCaptcha: boolean;
  captchaId?: string;
  message: string;
}

export type NioLoginMode = "sms" | "password";

export interface NioNativeLoginInput {
  mode: NioLoginMode;
  mobile: string;
  countryCode?: string;
  code?: string;
  password?: string;
  captcha?: NioCaptcha;
}

export interface AccountBridge {
  onCommand(callback: (command: string, selection?: AccountStatus) => void): () => void;
  onDataUpdated(callback: () => void): () => void;
  status(): Promise<AccountStatus>;
  login(): Promise<AccountStatus>;
  refresh(): Promise<AccountStatus>;
  vehicles(): Promise<AccountStatus>;
  select(id: string): Promise<AccountStatus>;
  logout(account?: string, forget?: boolean): Promise<AccountStatus>;
  sendLoginCode(input: { mobile: string; countryCode?: string; captcha?: NioCaptcha }): Promise<NioCodeResult>;
  nativeLogin(input: NioNativeLoginInput): Promise<AccountStatus>;
}
```

字段语义：
- `AccountStatus.loggedIn`：当前是否存在可用的 `SavedLogin`，被蔚来拒绝（`result === "reauth"`）后为 `false`，原因见 `message`；`expiresAt` / `lastRenewedAt` 为毫秒时间戳或 `null`。
- `message`：官网续期 / 会话状态提示，见 §2.4.4；`vehicleError`：车辆列表或已保存会话读取失败提示。
- `sendLoginCode` 的当前 TS 实现把 scripts/nio-login.ts#requestLoginCode 的返回值原样传回，运行时可能额外携带 `code` 字段；渲染层只读取契约字段，未来实现可省略 `code`。
- `NioNativeLoginInput.captcha` 仅为桥类型兼容保留；当前 nativeLogin 不使用该字段，验证码只通过 `sendLoginCode` 使用。

### 2.2 方法表

所有请求都通过 `ipcRenderer.invoke("nio:account", <action>, payload?)` 发往 electron/nio-account.ts 的 `ipcMain.handle("nio:account", ...)`（第 264 行）。

| 方法 | action | payload | 成功返回 | 行为与前置条件 |
|---|---|---|---|---|
| `status()` | `status` | 无 | `AccountStatus` | 直接返回 `account.status()`；不受 `interacting` 锁影响；不触发事件。 |
| `login()` | `login` | 无 | `AccountStatus` | 打开 1200×825 官网登录窗口，读取 `nio-account-info` Cookie；取消/关闭窗口抛 `已取消登录`；成功后切换分区、清空旧分区。受 `interacting` 锁保护。 |
| `refresh()` | `refresh` | 无 | `AccountStatus` | 调用 `account.refresh(true)` 强制续期；成功续期时 `onChanged()` -> `nio:data-updated`。未登录也返回状态（refresh 返回 false）。 |
| `vehicles()` | `vehicles` | 无 | `AccountStatus` | 需要已登录；重新调用 `discoverVehicles`；失败写入 `vehicleError` 但仍返回状态。 |
| `select(id)` | `select` | 车辆原始 id（字符串） | `AccountStatus` | 需要已登录且 `id` 在已发现 `cars` 中，否则抛 `请登录后选择账号下的车辆`；切换前等待在途拉取完成。 |
| `logout(account?, forget?)` | `logout` | 账号标识；是否从列表移除 | `AccountStatus` | 解除绑定，记录照常查看；`forget` 为真时从列表移除，记录不再显示但不删除。不要求事先登录。 |
| `sendLoginCode(input)` | `send-code` | `{ mobile, countryCode?, captcha? }` | `NioCodeResult` | 直接调用 `requestLoginCode`；**不受 `interacting` 锁影响**；不触发数据事件。 |
| `nativeLogin(input)` | `native-login` | `NioNativeLoginInput` | `AccountStatus` | 短信或密码登录，写入 `login-device.json` 指纹与 Black-Box，注入官网 Cookie 后提交；成功后 `onChanged(status)`（携带 selection）。受 `interacting` 锁保护。 |
| `onCommand(cb)` | 本地事件 | 无 | 取消订阅函数 | 订阅 `nio:command`，回调参数 `(command, selection?)`；返回的函数调用 `ipcRenderer.off`。 |
| `onDataUpdated(cb)` | 本地事件 | 无 | 取消订阅函数 | 订阅 `nio:data-updated`，回调无参数；返回取消订阅函数。 |

`interacting` 锁语义（electron/nio-account.ts 第 221-262 行）：
- `status` 与 `send-code` 先于锁判断，始终可用。
- 其余 `login` / `refresh` / `vehicles` / `select` / `logout` / `native-login` 在已有操作进行时立即抛 `账号操作正在进行`。
- `select`、`vehicles` 在未登录时抛 `请登录后选择账号下的车辆`。
- 每次成功变更后，`runAction` 比较前后 `profile` / `vehicleId`：有变化调用 `onChanged(status)`，否则调用 `onChanged(undefined)`。
- `onChanged` 在 electron/main.ts（第 406-418 行）中负责刷新托盘与面板、重新调度服务端任务，并决定向主窗口发送 `nio:command("selection", status)` 还是 `nio:data-updated`。

登录与续期边界（供新壳层保持行为）：
- 两个隔离分区轮换：`persist:nio-plus-account` 与 `persist:nio-plus-alternate`；仅在新账号提交成功后替换旧会话并清空旧分区。
- 登录窗口请求官网 `https://www.nio.cn/`；只接受域名 `nio.cn` / `www.nio.cn` 上名为 `nio-account-info` 的 Cookie；拒绝新窗口、下载与权限请求。
- 超时：交互式登录 5 分钟，隐藏续期 30 秒；隐藏续期在页面加载完成后再等待 8 秒读取 Cookie。窗口关闭或超时按错误处理。
- 会话文件为 userData/nio-session.enc（`encryptLocal` / `decryptLocal` + userData/session.key）；`login-device.json` 首次生成并复用。
- 自动续期：`installAccount` 创建 60 秒定时器，`start()` 立即执行一次 `renew()`；`stop()` 清除定时器并移除 `nio:account` handler。`NioSession` 使用 `LEAD_MS = 10 * 60_000`、`CHECK_MS = 6 * 3600_000`、`BACKOFF_MS = 5 * 60_000`。
- 切换账号或换车前 `beforeSwitch` 等待：`isFetchRunning().all`、`currentCheckin()`、`currentWelfare()`、`isStockWatchRunning()`、`serverHandle.isWriting()` 全部结束。

### 2.3 IPC 通道、事件与来源校验

| 方向 / 通道 | 形式 | 载荷 | 用途 |
|---|---|---|---|
| 渲染 -> 主 | `invoke("nio:account", action, payload?)` | 见 §2.2 | 账号操作。 |
| 主 -> 渲染 | `nio:command` | `(command: string, selection?: AccountStatus)` | 页面切换、侧栏、刷新、设置、选车结果。 |
| 主 -> 渲染 | `nio:data-updated` | 无 | 车况/账号数据更新，渲染层重新拉取状态与本地数据。 |

`nio:command` 的 command 取值：
- 菜单发送（electron/main.ts `installMenu`）：`sync`（设置…）、`sidebar`（切换边栏）、`refresh`（刷新）、`home`、`details`、`trips`、`trends`、`orders`、`checkin`、`tasks`（对应 CmdOrCtrl+1..7）。
- `selection`：仅由 `installAccount.onChanged` 在 profile 或 vehicleId 变化时发送，第二参数为完整 `AccountStatus`；`nativeLogin` 成功时也走该路径。
- `showMainWindow(page)` / 托盘面板 `open(page)`：页面字符串（托盘登录入口使用 `account`）。渲染层仅处理自身已知页面；未知值被忽略。
- 页面 id 全集来自 `src/Desktop.tsx` `pages`（含 `src/Workspace.tsx#sections`）：`home`、`details`、`trips`、`trends`、`orders`、`checkin`、`tasks`、`sync`、`account`。

来源校验（electron/nio-account.ts 第 264-270 行）：
- 仅当 `event.sender === owner.webContents`、`event.senderFrame === owner.mainFrame`、且 `new URL(owner.getURL()).origin === "http://127.0.0.1:${serverPort}"` 时处理；否则抛 `请从看板操作`。
- `owner()` 返回当前 `mainWindow`；窗口不存在时同样拒绝。托盘面板调用同一 `nio:account` 通道会被拒绝。
- Tauri 对应要求：按 window label + capability + origin 做同等校验，登录 WebView 不得注册账号 command。

### 2.4 错误文本约定

#### 2.4.1 通道错误与渲染层清洗

- Electron 将主进程抛出的 Error 包装为：`Error invoking remote method 'nio:account': Error: <message>`。`ipcRenderer.invoke` 以 rejected Promise 返回。
- `src/components/NioAccountPanel.tsx` 第 112-115 行 `cleanError` 做唯一清洗：
  ```ts
  const message = err instanceof Error ? err.message : "账号操作失败";
  return message.replace(/^Error invoking remote method .*?: Error: /, "");
  ```
- 清洗后直接以 React 文本渲染到 `.nas-error`（不解析 HTML）。除前缀剥离外不做模糊匹配、脱敏或改写。
- 因此 Tauri shim / command 只需保证 rejected Error 的 `message` 为下文中的用户可读中文（不带 Electron 前缀也可被 `cleanError` 原样显示）；不要依赖或伪造 Electron 包装前缀。
- `NioAccountPanel` 其他异常兜底：`账号操作失败`；`Desktop.tsx` 兜底为 `无法读取车辆`、`同步失败`、`车辆切换失败，请在蔚来账号中重新读取车辆。`。

#### 2.4.2 主进程固定错误文本（electron/nio-account.ts）

| 触发点 | 文本 |
|---|---|
| IPC 来源校验失败 | `请从看板操作` |
| 并发账号操作 | `账号操作正在进行` |
| 未登录调用 vehicles/select，或 select 的 id 不在车辆列表 | `请登录后选择账号下的车辆` |
| 官网窗口取消或关闭 | `已取消登录` |
| 官网窗口超时（交互 5 分钟 / 隐藏 30 秒） | `官网响应超时，请稍后重试` |
| 官网导航到 HTTP 错误页 | `蔚来官网暂时无法访问（HTTP <status>）` |
| 读取官网 Cookie 失败 | `读取官网会话失败` |
| 无法加载 `https://www.nio.cn/` | `无法打开蔚来官网，请检查网络连接` |
| 车辆列表发现失败（写入 `vehicleError`） | `读取车辆列表失败，请检查网络及账号车辆权限后重试。签到和订单可单独使用。` |
| 旧版会话密文（写入 `vehicleError`） | `旧版会话已停用，请重新登录蔚来账号（只会进行一次）` |
| 已保存会话读取/解密/解析失败（写入 `vehicleError`） | `读取已保存的会话失败，请重新登录` |
| cars 为空（`NioSession.setCars` 写入 `vehicleError`） | `账号下未找到可用车辆` |

当前代码中 `loginWithSms` / `loginWithPassword` 的网络异常可能直接携带底层 Error message 返回；新实现应在保留已知映射的同时避免泄露敏感信息。

#### 2.4.3 登录网关错误映射（scripts/nio-login.ts#loginErrorMessage）

`sendLoginCode` 与 `nativeLogin` 通过以下映射返回中文消息（`message` 为官网 `display_msg` / `message`，缺省使用右侧文本）：

| result_code | 文本 |
|---|---|
| `frequent_operation` | `操作频繁，请稍后再试`（或官网 message） |
| `vc_sending_upper_limit_reached` | `短信获取次数已达当日上限` |
| `vc_expired` | `验证码已过期，请重新获取` |
| `vc_validation_failed` | `验证码错误，请重试` |
| `vc_validation_failed_times` | `验证码错误次数过多，请稍后再试` |
| `no_registration` | `该手机号尚未注册，请先注册蔚来账号` |
| `require_captcha` | `需要完成安全验证` |
| `password_error` / `password_incorrect` / `mobile_password_error` | `手机号或密码不正确` |
| 其他 | 官网 message；否则 `登录失败（<code 或 未知错误>）` |

其他固定消息：`请输入正确的手机号`（`invalid_mobile`）、`验证码已发送`（成功）、`登录失败`（缺省）、`登录响应中未找到会话凭据`、`无法获取登录加密公钥`。

#### 2.4.4 AccountStatus.message / vehicleError 状态文本与 NioSession 认证错误（scripts/nio-session.ts、electron/nio-account.ts）

- `官网账号已切换，请重新登录`
- `官网会话需要重新登录`
- `官网暂未签发新凭据`
- `官网续期暂时失败，稍后自动重试`
- `当前授权被拒绝，请检查账号权限或重新登录`
- `新授权仍被拒绝，请检查账号权限或重新登录`
- `请先登录蔚来账号`（`NioSession.request` 抛出的 `NioAuthError`）
- `vehicleError` 另见 §2.4.2。

#### 2.4.5 渲染层校验提示（NioAccountPanel.tsx）

- `请输入正确的 11 位手机号`、`请输入短信验证码`、`请输入密码`
- `验证码已发送，请查收短信`（成功提示）
- `获取验证码失败`（`sendLoginCode` 返回 `ok=false` 且无 message）
- `验证码组件加载失败`、`验证码组件加载失败，请检查网络`、`验证码组件初始化失败，请稍后重试`、`安全验证失败，请重试`
- 验证码默认 `CAPTCHA_ID = "7dbe434c7764491daa9aea89c26f4836"`，脚本 `https://cstaticdun.126.net/load.min.js`；`captchaId` 缺省时使用该值，`type` 缺省为 `netease`。

---

## 3. window.nioTray（托盘面板）

### 3.1 类型（src/lib/tray-bridge.ts）

```ts
export interface TrayActionResult {
  ok: boolean;
  error?: string;
}

export interface TrayBridge {
  close(): void;
  open(page?: string): void;
  refresh(): Promise<TrayActionResult>;
  checkin(): Promise<TrayActionResult>;
  welfare(): Promise<TrayActionResult>;
  selectCar(id: string): Promise<TrayActionResult>;
  quit(): void;
  resize(height: number): void;
  onRefresh(callback: () => void): () => void;
}
```

### 3.2 方法表

`electron/tray-preload.ts` 对同一通道 `nio:tray` 混用两种方式：`invoke` 用于需要结果的业务动作，`send` 用于窗口控制与 `resize`；`electron/tray-panel.ts` 同时注册 `ipcMain.handle("nio:tray", onInvoke)` 与 `ipcMain.on("nio:tray", onMessage)`。

| 方法 | 发送方式 | action | payload | 返回 / 行为 |
|---|---|---|---|---|
| `close()` | `send` | `close` | 无 | 隐藏面板（`hide()`）。 |
| `open(page?)` | `send` | `open` | `page?: string` | 先隐藏面板，再调用 `onShowWindow(typeof payload === "string" ? payload : undefined)`；主进程随后显示/聚焦主窗口并向其发送 `nio:command(page)`（若提供）。`TrayPanel` 登录入口使用 `open("account")`。 |
| `refresh()` | `invoke` | `refresh` | 无 | POST `/api/fetch-now`；完成后向面板发送 `nio:tray:refresh`；返回 `TrayActionResult`。 |
| `checkin(account?)` | `invoke` | `checkin` | 账号标识（可选） | POST `/api/fetch-checkin`，请求头 `X-NIO-Checkin: submit`，指定了账号时加 `X-Account`（`welfare(account?)` 相同）；完成后发送 `nio:tray:refresh`；返回 `TrayActionResult`。 |
| `welfare()` | `invoke` | `welfare` | 无 | POST `/api/welfare/refresh`；完成后发送 `nio:tray:refresh`；返回 `TrayActionResult`。 |
| `selectCar(id)` | `invoke` | `select` | 字符串车辆 id | 非字符串返回 `{ ok: false, error: "车辆参数无效" }`；调用主进程 `account.select(id)`；成功返回 `{ ok: true }` 并发送 `nio:tray:refresh`；失败返回 `{ ok: false, error: <err.message 或 切换车辆失败> }`。 |
| `quit()` | `send` | `quit` | 无 | 调用 `onQuit()`：设置 `isQuitting = true` 并 `app.quit()`。 |
| `resize(height)` | `send` | `resize` | 高度数字 | 仅接受有限数字；向上取整并 clamp；见 §5.3。无效值静默忽略。 |
| `onRefresh(cb)` | 本地事件 | 无 | 无 | 订阅 `nio:tray:refresh`（无参数），返回取消订阅函数。 |

### 3.3 来源校验与错误约定

- `onInvoke`（`ipcMain.handle`）用 `isFromPanel` 校验：`event.sender === win.webContents`、`event.senderFrame === win.mainFrame`、`new URL(sender.getURL()).origin === "http://127.0.0.1:${port}"`。不满足时**抛错** `请从状态栏面板操作`（rejected Promise，由 `TrayPanel.tsx` 的 catch 显示）。
- `onMessage`（`ipcMain.on`）来源不是面板时**静默忽略**（不抛错、不响应）。`resize` 的非法 payload 也静默忽略。
- `runJson`（electron/tray-panel.ts 第 138-147 行）把后端 JSON 响应归一化为 `TrayActionResult`：
  - HTTP 非 2xx 或 `body.ok === false` -> `{ ok: false, error: body.error ?? "请求失败 (<status>)" }`；
  - fetch 异常 -> `{ ok: false, error: err.message 或 "请求失败" }`。
- `onInvoke` 未知 action -> `{ ok: false, error: "未知操作" }`。
- 面板显示等待本地服务端口：最多 60 次 × 100ms，失败抛 `本地服务尚未启动`（由 `show` 的 catch 记录日志，不走 IPC 返回）。
- 渲染层兜底：`TrayPanel.tsx` 对 `result.error` 缺失显示 `操作失败`，异常兜底 `操作失败`；toast 约 2600ms 自动消失。

### 3.4 托盘控制器行为（electron/tray.ts、electron/status.ts）

- 图标：优先 `electron-dist/icons/trayTemplate.png`，其次 `electron/icons/trayTemplate.png`；均通过 `nativeImage#setTemplateImage(true)` 设为 macOS 模板图；找不到时使用内嵌 PNG data URL 并同样设为模板图。构建脚本 scripts/build-electron.mjs 会复制 electron/icons（含 `trayTemplate.png`、`trayTemplate@2x.png`）。
- 初始化：`new Tray(icon)`，`setToolTip("NIO Mate")`，立即 `update()`，并每 **30 秒**（`setInterval(update, 30_000)`）刷新状态与菜单。`destroy()` 清除定时器并销毁 tray。
- 状态（electron/status.ts#readTrayStatus）：
  - 读取 envFile 中的 `NIO_TRAY_DISPLAY`（解析规则见 `src/lib/tray-display.ts#parseTrayDisplay`；默认 `soc,range`；支持 `soc`、`range`、`actual_range`、`vehicle_state`、`mileage`、`orders`；未知字段忽略；全空回退默认；无数据时标题为空，只显示图标）。
  - 读取 dataDir 下 `vehicle.json`、`last-fetch.json`、`last-fetch-change.json`、`change.json`，生成 `title` 与多行 `tooltip`（含车辆拉取/换电拉取间隔、最近成功/失败时间与错误）。
  - macOS：`tray.setTitle(status.title)`；所有平台：`tray.setToolTip(status.tooltip)`。
- 菜单项（每次 `update()` 重建）：
  1. 状态标题（disabled）
  2. `立即刷新（车辆 + 换电）` -> `onRefresh`（electron/main.ts `triggerRefreshAll` POST `/api/fetch-now`）
  3. `打开看板` -> `onShowWindow()`
  4. `车辆拉取：<reasonLabel> · <间隔>`（disabled）
  5. `换电拉取：每 <间隔>`（disabled）
  6. `退出` -> `onQuit()`
  - macOS 不在图标上常驻 context menu，右键时 `tray.popUpContextMenu(currentMenu)`；非 macOS `tray.setContextMenu(menu)`。
- 点击行为：
  - macOS 且提供 `onTogglePanel`（electron/main.ts 仅在 `process.platform === "darwin"` 创建面板控制器）：左键若面板可见则 `onHidePanel()`，否则 `onTogglePanel(bounds)`；右键弹出原生菜单。
  - 其他平台或无面板控制器：左键 `onShowWindow()`（显示主窗口）。
- 刷新失败在 `refreshMenu` 中 `console.error("[tray] refresh failed", err)`，`finally` 仍调用 `update()`。

### 3.5 托盘面板数据与渲染（scripts/tray-panel.ts、src/TrayPanel.tsx）

- 面板页面为 `/tray.html`（src/tray-main.tsx -> `TrayPanel`），UI 通过 `GET /api/tray` 获取 `TrayDashboard`（类型见 src/lib/tray-panel.ts，构造见 scripts/tray-panel.ts#buildTrayDashboard）。
- 面板首次加载、`nio:tray:refresh` 事件以及面板内部每 30 秒定时器都会重新请求 `/api/tray`。
- 面板内容变化（`board` 或 `toast` 更新）时按 `scrollHeight + 2` 调用 `bridge.resize(...)` 自适应高度；`resize` 的约束见 §5.3。
- scripts/tray-panel.test.ts 冻结的数据规格：空数据目录安全默认值（`ok: true`、`loggedIn: false`、`soc: null`、`locked: null`、`checkedIn: false`、`claimable: 0`、`vehicleReason: "day"`、`vehicleIntervalSec: 1800`、`changeIntervalSec: 86400`、`logs: []`）、车况/签到/福利聚合（含 `locked` / `openDoors` / `credit` 取中心积分）、事件跨日失效（`run_day` 不是当天则不计今日签到）、时间辅助格式化边界。

---

## 4. 主窗口

### 4.1 BrowserWindow 参数（electron/main.ts 第 291-315 行）

| 项 | 值 / 行为 |
|---|---|
| 初始尺寸 | 来自 `initialWindowPlacement()`：默认 `DEFAULT_WINDOW_SIZE = { width: 1180, height: 790 }`，并约束到保存值与当前工作区（见 §4.5）。 |
| 最小尺寸 | `minWidth: 960`、`minHeight: 640`（同 `MIN_WINDOW_SIZE`）。 |
| 显示 | `show: false`，`ready-to-show` 后 `show()`。 |
| macOS 窗口样式 | `titleBarStyle: "hiddenInset"`、`trafficLightPosition: { x: 18, y: 19 }`、`vibrancy: "sidebar"`、`visualEffectState: "followWindow"`、`backgroundColor: "#00000000"`；非 darwin 不设置这些字段。 |
| 标题 | `"NIO Mate"`。 |
| webPreferences | `contextIsolation: true`、`nodeIntegration: false`、`sandbox: true`、`preload: path.join(__dirname, "preload.cjs")`、`backgroundThrottling: true`。 |
| 页面 URL | `http://127.0.0.1:${serverPort}/`；首次运行（新建 config.env）额外 `?setup=1`，`Desktop.tsx` 据此把初始页设为 `account`。 |
| 加载 | `await mainWindow.loadURL(url)`；导航限制、新窗口处理、日志与崩溃监听见 §4.2。 |

### 4.2 生命周期与安全

- 本地服务：`startAppServer({ host: "127.0.0.1", port: 17659, staticDir, dataDir, envFile, enableScheduler: true, deferInitialTick: true, onDataUpdated })`；端口 17659 被占用时 scripts/app-server.ts 自动回退到随机端口（`serverPort` 为实际端口），日志记录回退。服务端自身对 Host / Origin 做同源校验。
- 导航限制：`will-navigate` 目标 origin 不等于本地服务 origin 时 `preventDefault()`。
- 新窗口：`setWindowOpenHandler` 一律 `deny`，并用 `shell.openExternal(target)` 打开外部 URL。
- 诊断日志：`console-message` 输出 `[renderer:${level}] ...`；`did-fail-load` 输出 `[did-fail-load] ...`。
- DevTools：仅当 `!app.isPackaged && process.env.NIO_DEVTOOLS === "1"` 时 `openDevTools({ mode: "detach" })`。
- 渲染器崩溃恢复：`render-process-gone` 记录 `[render-process-gone]`；若正在退出或无端口则不处理；否则销毁旧窗口、置空 `mainWindow`，**400ms** 后若仍未退出且端口存在，重新 `createWindow(port, false)`（不重置为首次运行），失败日志 `[window] recreate after renderer crash failed`。
- 窗口位置保存：`resize` / `move` 触发 500ms 防抖保存（`scheduleWindowStateSave`）；`close` 与 `before-quit` 立即保存；`win.getNormalBounds()` 写入 userData/window-state.json。

### 4.3 关闭、单实例、Dock 与退出

- **关闭隐藏到托盘**：主窗口 `close` 事件先清除状态定时器并保存窗口状态；若 `isQuitting` 为 false，则 `event.preventDefault()`、`mainWindow.hide()`，并调用 `notifyHiddenToTray()`。`closed` 事件清空定时器和 `mainWindow`。`window-all-closed` 为空处理，关闭窗口不退出。
- **首次隐藏通知**：每个进程仅一次（`trayHiddenNotified`），前提 `Notification.isSupported()`；内容为 title `NIO Mate`、body `窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。`；无点击回调。
- **单实例**：启动时 `app.requestSingleInstanceLock()`；未获得则立即 `app.quit()`。获得后监听 `second-instance` -> `showMainWindow()`；`app.whenReady()` 后执行 `boot()`，失败记录并 `app.quit()`。
- **Dock 激活**：`app.on("activate", () => showMainWindow())`。
- **退出**：`before-quit` 设 `isQuitting = true`，清除窗口状态定时器并保存，销毁托盘与托盘面板控制器，`account.stop()`，`serverHandle.close()`。托盘菜单/面板 `quit` 与菜单 `quit` role 都最终走此路径（托盘主动退出先设 `isQuitting = true`）。
- **显示主窗口**：`showMainWindow(page?)` 若已有窗口：最小化则 `restore()`，`show()`、`focus()`，并在提供 `page` 时向窗口发送 `nio:command(page)`；无窗口且 `serverPort` 可用时先 `createWindow(serverPort, false)` 再发送 page。
- **启动变量与配置**：`boot()` 设置 `NIO_APP_MODE=electron`、`NIO_PROJECT_ROOT=app.getAppPath()`、`NIO_USER_DATA`、`NIO_DATA_DIR`、`NIO_ENV_FILE`；`ensureConfigFile` 在 config.env 不存在时从 resources/config.env.example、deploy/.env.example 或 config.env.example 复制（均无则写默认内容）；`sanitizeConfigPlaceholders` 清理模板占位 token；`migrateLegacyUserData` 在 userData 同级 nio-dash-plus 且当前无 config.env 时一次性复制 `LEGACY_USER_DATA_FILES`（`config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data`、`profiles`），`NIO_SKIP_LEGACY_MIGRATION=1` 可跳过。

### 4.4 GPU 开关（Electron 特定 workaround）

- 当 `process.env.NIO_DISABLE_GPU !== "0"`（默认，未设置即生效）：
  - `app.disableHardwareAcceleration()`；
  - 追加 Chromium switches：`disable-gpu`、`disable-gpu-compositing`、`disable-accelerated-2d-canvas`、`disable-accelerated-video-decode`。
- 仅当 `NIO_DISABLE_GPU=0` 时保留硬件加速。
- 注释说明其针对 macOS 26 + Electron 35 的 GPU 进程崩溃（exit_code=15）。Tauri / WKWebView 无等价开关，迁移时应删除并在目标 macOS 版本重测（见 docs/rust-tauri-migration-plan.md §7.1）。

### 4.5 window-state.json 与多屏 clamp（src/lib/window-state.ts）

- 文件：userData/window-state.json，内容为 `WindowBounds` JSON `{ x, y, width, height }`（整数像素，来自 `getNormalBounds()`）。
- 写入：`resize` / `move` 后 500ms 防抖；`close` 与 `before-quit` 同步写入；窗口已销毁、最小化或宽高 `<= 0` 时跳过；异常仅记录警告。
- 读取解析 `parseWindowBounds(raw)`：要求对象且 x/y/width/height 均为有限数字，width/height `> 0`；四个值全部 `Math.round`；否则返回 `null`。
- 放置计算 `clampWindowBounds(saved, workAreas)`（`workAreas` 来自 `screen.getAllDisplays().map(d => d.workArea)`）：
  1. 过滤非法工作区（非对象、字段非有限数或宽高 `<= 0`）。
  2. `width = max(960, round(saved?.width ?? 1180))`，`height = max(640, round(saved?.height ?? 790))`。
  3. 若无有效工作区：有 saved 返回 `{x, y, width, height}`，否则仅返回 `{width, height}`。
  4. 对每个工作区计算 saved（用上一步宽高）与工作区交集；仅当交集 `width >= 80` 且 `height >= 40` 才认为在该屏；取交集面积最大者（面积相等时保留遍历到的第一个，遍历顺序同 `display` 列表）。
  5. 无 saved 或未命中任何屏：以 `areas[0]`（主屏）裁剪尺寸为 `min(width, floor(area.width))`、`min(height, floor(area.height))`，**不返回 x/y**，由 Electron 居中。
  6. 命中屏幕：`fitWidth = min(width, floor(area.width))`、`fitHeight = min(height, floor(area.height))`；`x = clamp(round(saved.x), area.x, area.x + area.width - fitWidth)`，`y = clamp(round(saved.y), area.y, area.y + area.height - fitHeight)`；`clamp(value, min, max)` 在 `max < min` 时返回 `min`。
- 规格测试（src/lib/window-state.test.ts）：
  - 主屏 `{x:0,y:25,width:1440,height:875}`，副屏 `{x:1440,y:0,width:1920,height:1080}`。
  - 非法/缺字段/宽高非正 -> `null`；小数取整。
  - 无记录或离屏 -> 1180×790 且无 x/y；屏内坐标保持；拖出边界被 clamp（例如 `{400,500,1180,790}` -> `{x:260,y:110}`）；过小被抬到 960×640；副屏位置保留；超大窗口被裁到当前工作区 `1440×875`。

---

## 5. 托盘面板（macOS 弹出看板）

### 5.1 BrowserWindow 参数（electron/tray-panel.ts 第 48-74 行）

| 项 | 值 |
|---|---|
| 常量 | `PANEL_WIDTH = 342`、`DEFAULT_HEIGHT = 470`、`GAP = 6`。 |
| 尺寸 | `width: 342`、`height: 470`；`resizable: false`、`movable: false`、`minimizable: false`、`maximizable: false`、`fullscreenable: false`。 |
| 外观 | `frame: false`、`transparent: true`、`backgroundColor: "#00000000"`、`hasShadow: false`、`roundedCorners: false`、`skipTaskbar: true`、`alwaysOnTop: true`、`title: "NIO Mate"`。 |
| 层级与空间 | 创建后 `setAlwaysOnTop(true, "pop-up-menu")`；`setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true })`。 |
| webPreferences | `contextIsolation: true`、`nodeIntegration: false`、`sandbox: true`、`preload: path.join(__dirname, "tray-preload.cjs")`、`backgroundThrottling: true`。 |
| 页面 | `${origin()}/tray.html`，`origin() = "http://127.0.0.1:${port()}"`。 |
| 安全 | `setWindowOpenHandler` 一律 `deny`；`will-navigate` 非本地 origin 时 `preventDefault()`。 |
| 失焦隐藏 | `blur` 事件：若 DevTools 未打开（`!win.webContents.isDevToolsOpened()`）则 `hide()`。 |

### 5.2 定位、显示与 350ms 防抖

- `place(bounds)`（tray icon 的 `Electron.Rectangle`）：
  - `anchor = bounds`；`display = screen.getDisplayMatching(bounds)`；`area = display.workArea`；`[width, height] = win.getSize()`。
  - 水平居中：`x = round(bounds.x + bounds.width / 2 - width / 2)`，再 clamp 到 `[area.x + 8, area.x + area.width - width - 8]`（`Math.max(area.x + 8, Math.min(x, area.x + area.width - width - 8))`）。
  - 垂直：`y = round(bounds.y + bounds.height + 6)`（`GAP`）。
  - 高度上限：`maxHeight = Math.max(240, area.y + area.height - y - 8)`；若当前高度 `> maxHeight` 则 `setBounds({ x, y, width, height: maxHeight })`，否则保持高度。
- `show(bounds)`：`ensureWindow()`（必要时等待端口，60×100ms）-> 设置 anchor -> `place` -> `show()`、`focus()` -> 向页面发送 `nio:tray:refresh`。
- `hide()`：仅当窗口存在且可见时记录 `lastHiddenAt = Date.now()` 并 `hide()`。
- `toggle(bounds)`：窗口可见则 `hide()`；否则若 `Date.now() - lastHiddenAt < 350`（毫秒）则直接返回（避免点击托盘图标时先因失焦隐藏又立即重开）；否则 `show(bounds)`，失败记录 `[tray-panel] show failed`。
- 面板创建失败（`loadURL` 异常）：销毁并置空窗口，重新抛出；下次点击可重试。

### 5.3 resize IPC clamp

`onMessage` 处理 `resize`（electron/tray-panel.ts 第 186-194 行）：
- 要求 `win` 存在且 payload 为有限数字，否则忽略。
- `area = screen.getDisplayMatching(anchor ?? win.getBounds()).workArea`；`top = win.getBounds().y`。
- `maxHeight = Math.max(240, area.y + area.height - top - 8)`。
- `height = Math.max(220, Math.min(Math.ceil(payload), maxHeight))`。
- 保持 `x` 与 `width` 不变，只更新 `y: top` 和 `height`。
- 因此：最小高度 220；最大高度至少 240（即使底部空间不足 240 也以 240 为上限）；小数向上取整。

### 5.4 面板 IPC 与事件汇总

- 窗口 -> 主：`nio:tray`（见 §3.2 / §3.3）。
- 主 -> 窗口：`nio:tray:refresh`，在 `show()`、`refresh` / `checkin` / `welfare` / `select` 完成后、以及主窗口服务端 `onDataUpdated` 与账号 `onChanged` 调用 `trayPanelController.notify()` 且面板可见时发送。
- 托盘面板仅在 `process.platform === "darwin"` 创建（electron/main.ts `setupTray`）；`onSelectCar` 调用 `account?.select(id)`，`onShowWindow` 调用 `showMainWindow(page)`，`onQuit` 设置 `isQuitting = true` 后 `app.quit()`。

---

面板显示一辆还是全部车辆（Tauri 新增）：页面调用 `showAll(all)`，壳层写入 `panel.json`，打开时经 `window.nioTrayAll` 传给页面。

面板的「电台」（Tauri 新增，见 ADR 0021）：

- 面板页面里的播放器是唯一发声的地方。壳层打开面板时经 `window.nioRadioShown` 传入 `{ panel, widget }`，变化时调用 `window.nioRadioShow(shown)`；两项都为 `false` 时停止播放，也不请求节目单。
- `radio-state`：只接受面板窗口，把播放器状态（`RadioNow`，见 `src/lib/radio.ts`）转给电台小组件的 `window.nioRadioTell(now)`，壳层另存一份供之后打开的小组件使用。只在状态、节目或位置改变时发送，进度由小组件自己往前算。
- `radio-open`：用默认浏览器打开完整版。
- 面板是否显示「电台」存在 `panel.json` 的 `radio`；主窗口用命令 `radio_shown(place?, on?)` 读取或修改两项（`place` 为 `panel` 或 `widget`）。

有新内容时由壳层直接调用页面里的函数（Tauri 新增），页面不轮询：

- `window.nioTrayRefresh()`：面板和车辆小组件重新读取数据，等同于 `nio:tray:refresh`。
- `window.nioDataUpdated()`：主窗口重新读取数据，触发 `onDataUpdated`。
- `window.nioCommand(command)`：主窗口打开某一页或执行菜单命令，触发 `onCommand`，等同于 `nio:command`。

### 5.5 桌面小组件（Tauri 新增）

窗口 `widget` 加载 `/tray.html?widget`，注入同一份 `window.nioTray`，经 `tray_invoke` 调用；只有小组件能用 `widget-size`、`widget-drag`、`widget-menu`、`widget-show`。`widget-menu` 的参数是 `[显示什么, 大小]` 两组选项，大小为 `small` 或 `medium`。选了其中一项时，壳层调用 `window.nioWidgetShow(shows, medium)`。开关、位置、显示哪辆车和大小存在 `widget.json`，打开时经 `window.nioWidgetShows` 和 `window.nioWidgetMedium` 传给页面。做法和理由见 ADR 0020。

窗口 `radio-widget` 加载 `/tray.html?radio-widget`，开关和位置单独存在 `radio-widget.json`；`shows` 为 `player` 时收起节目单。它用 `radio` 控制面板里的播放器，参数为 `{do:"toggle"}`、`{do:"next"}`、`{do:"play",id}`、`{do:"seek",to}` 或 `{do:"skip",by}`（秒），其他形状返回 `ok: false`。

### 5.6 系统小组件（Tauri 新增）

面板页面每次读到数据后调用 `systemWidget(board)`（`SystemWidgetBoard`，见 `src/lib/tray-panel.ts`），经 `tray_invoke` 的 `system-widget` 交给壳层，只接受面板窗口。壳层写入 `<数据目录>/system-widget/`（`cars.json` 和车图），看得见的内容变了才让系统重新加载小组件。点小组件里的车会打开 `nio-mate://car/<车辆编号>`，壳层显示主窗口并切换到这辆车。做法和理由见 ADR 0048。

## 6. 应用菜单、快捷键、登录项与通知点击

### 6.1 菜单（仅 macOS 安装：`if (process.platform === "darwin") installMenu()`）

菜单项 `设置…`、`切换边栏`、`刷新`、页面项通过 `send(command)` 发送：先 `showMainWindow()`，再 `mainWindow?.webContents.send("nio:command", command)`。

| 菜单 | 项 | 快捷键 | 行为 |
|---|---|---|---|
| `app.name` | 设置… | `CmdOrCtrl+,` | `send("sync")` |
| `app.name` | 登录时打开（checkbox） | 无 | 初始 `checked = app.getLoginItemSettings().openAtLogin`；点击 `app.setLoginItemSettings({ openAtLogin: item.checked })`（登录项启动 / Open at Login）。 |
| `app.name` | about / services / hide / hideOthers / unhide / quit | Electron 标准 role | `quit` 走 `before-quit`。 |
| 文件 / 编辑 | `role: "fileMenu"`、`role: "editMenu"` | 标准 role | — |
| 显示 | 切换边栏 | `CmdOrCtrl+Alt+S`（即 Alt+S 组合的 macOS 表示） | `send("sidebar")` |
| 显示 | 刷新 | `CmdOrCtrl+R` | `send("refresh")` |
| 显示 | 车辆概览 | `CmdOrCtrl+1` | `send("home")` |
| 显示 | 全部车况 | `CmdOrCtrl+2` | `send("details")`；打开概览页并展开最下面的「全部车况」，不是单独的页面 |
| 显示 | 行程地图 | `CmdOrCtrl+3` | `send("trips")` |
| 显示 | 历史趋势 | `CmdOrCtrl+4` | `send("trends")` |
| 显示 | 服务订单 | `CmdOrCtrl+5` | `send("orders")` |
| 显示 | 积分签到 | `CmdOrCtrl+6` | `send("checkin")` |
| 显示 | 自动任务 | `CmdOrCtrl+7` | `send("tasks")` |
| 显示 | 缩放 / 全屏 | `resetZoom`、`zoomIn`、`zoomOut`、`togglefullscreen` | Electron 标准 role |
| 窗口 | `role: "windowMenu"` | 标准 role | — |

页面名称与 `src/Desktop.tsx` 的 `pages` / `src/Workspace.tsx#sections` 对齐；`sync` 与 `account` 不在 Cmd+1..7 列表中，但可作为命令发送。

### 6.2 托盘菜单与“列表项启动”

- 托盘图标菜单中的 `打开看板` 项调用 `onShowWindow()` 打开/聚焦主窗口，是托盘侧的主要启动入口；`立即刷新（车辆 + 换电）` 触发全量刷新；`退出` 退出应用。菜单项每次 30 秒状态刷新时重建。
- 主窗口菜单的 `登录时打开` 是登录项启动开关（见 §6.1）；`CmdOrCtrl+1..7` 为页面列表项启动（切换主窗口页面）。
- 首次显示/启动入口：`activate`（Dock）、`second-instance`、托盘菜单 `打开看板`、托盘面板 `open()`、菜单 `发送 page` 均走 `showMainWindow`。

### 6.3 通知与点击行为

所有系统通知先检查 `Notification.isSupported()`；不支持则跳过。

| 来源 | 通知标题 / 正文 | 点击行为 |
|---|---|---|
| 主窗口首次隐藏到托盘（`notifyHiddenToTray`） | title `NIO Mate`；body `窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。` | 无点击回调；用户点击菜单栏图标恢复。 |
| 库存提醒（旧版 Electron；Rust 版只在重新有货时提醒，标题固定为 `item.name + " 有货"`；`setStockWatchAlertHandler`，electron/main.ts 第 422-435 行） | 每个 item：title = `item.name + (item.status === "in_stock" ? " 有货" : " 库存更新")`；body：非 `in_stock` 时 `item.label`，`in_stock` 时 `item.goodsName ? `${item.goodsName} 现在有货了` : "监控的商品现在有货了"`。 | 点击：若 `item.url` 存在先 `shell.openExternal(item.url)`，再 `showMainWindow()`。 |
| 车况告警（`setVehicleAlertHandler`，electron/main.ts 第 437-444 行） | 每个 `VehicleAlert` 的 `alert.title` / `alert.body`，来自 scripts/vehicle-alerts.ts。 | 点击：`showMainWindow()`。 |

车况告警规则（scripts/vehicle-alerts.ts，默认阈值与文案）：
- 默认配置 `DEFAULT_VEHICLE_ALERT_CONFIG = { lowSoc: 20, tyreMinBar: 2.2, tyreMaxBar: 3.4, tyreMaxTemp: 75, cooldownMs: 6 * 60 * 60 * 1000 }`；环境变量 `NIO_ALERT_LOW_SOC`（`0` 关闭低电量提醒；负数或非数值回退 20）、`NIO_ALERT_COOLDOWN_MIN`（有限分钟且 `> 0` 才覆盖默认 360 分钟）。
- 低电量（key `low_battery`）：`soc <= lowSoc` 且 `charge_state !== 1`；title `车辆电量偏低`，body `当前电量 ${fmtSoc(soc)}%`，有续航时追加 `，实际续航 ${actualRange} km`；冷却 `cooldownMs`。
- 未锁车（key `unlocked`）：`vehicle_lock_status === 0`、`vehicle_state` 为 2（驻车）或 3（充电中），且 `DOOR_AJAR_KEYS` 七项（含 `second_charge_port_ajar_status`）全部为 1（关闭；缺省不算开启），连续满 5 分钟才提醒；title `车辆未上锁`，body `车辆已驻车但尚未上锁，请确认后锁车`；冷却 `cooldownMs`。
- 充电完成（key `charge_complete`）：`charge_state === 2`；title `充电完成`，body 有电量时 `电量已充至 ${fmtSoc(soc)}%`，否则 `车辆充电已完成`；`cooldownMs: null`（只在进入该状态时提醒一次）。
- 胎压/胎温（key `tyre`）：四轮 `*_wheel_press_bar` 超出 `[tyreMinBar, tyreMaxBar]` 或 `*_wheel_temp > tyreMaxTemp`，仅统计 `press > 0` 的胎压；title `胎压异常`，body 列出异常项并附当前配置的正常范围（默认 `2.2–3.4 bar`，胎温 `≤ 75°C`）；冷却 `cooldownMs`。
- 状态持久化于 dataDir/vehicle-alerts.json；`dispatchVehicleAlerts` 在每次成功车况拉取后评估，提醒同时写 `appendFetchLog("vehicle", "info", "提醒 · ...")`，并调用 `notifyInBackground(alert.title, alert.body, "vehicle")`。
- Webhook（scripts/notify.ts）：仅当 `NIO_NOTIFY_WEBHOOK` 非空时启用；POST JSON，超时 8 秒，`redirect: "error"`，失败不影响主流程；成功时 `recordNotificationToDb(tag, title, body)`。payload 形态：飞书 `{ msg_type: "text", content: { text } }`、企业微信 `{ msgtype: "text", text: { content: text } }`、钉钉 `{ msgtype: "text", text: { content: text } }`，其他地址 `{ title, body, text, tag, at }`（`text = body ? title + "\n" + body : title`）。

---

## 7. Tauri 映射要求

> 依据 docs/rust-tauri-migration-plan.md §7.2；本节只约束接口语义，不限定具体 command 命名实现细节，但推荐如下映射。

| Electron | Tauri 建议 |
|---|---|
| `invoke("nio:account", "status" \| "login" \| "refresh" \| "vehicles" \| "select" \| "logout" \| "send-code" \| "native-login", payload)` | commands：`account_status`、`account_login`、`account_refresh`、`account_vehicles`、`account_select`、`account_logout`、`account_send_code`、`account_native_login`；返回值与 rejection 文本同 §2。 |
| `invoke("nio:tray", action, payload)` / `send("nio:tray", action, payload)` | 面板命令（如 `tray_close`、`tray_open`、`tray_refresh`、`tray_checkin`、`tray_welfare`、`tray_select_car`、`tray_quit`、`tray_resize`），或单 command + action 分发；保持 `TrayActionResult` 与发送/调用的错误语义差异（invoke 抛来源错误，send 静默忽略非法来源）。 |
| `nio:command` | `emit` / `listen`；载荷 `{ command, selection? }`，shim 解包为 `callback(command, selection)`。 |
| `nio:data-updated` | `emit` / `listen`；无载荷。 |
| `nio:tray:refresh` | `emit` / `listen`；无载荷。 |
| 登录 WebView（`nio.cn`） | 不注入业务 shim、不注册任何业务 command；仅主窗口顶层 frame 与托盘面板可调用。 |
| `-webkit-app-region` 拖拽区（src/desktop.css 的 `.title-drag`、`.mac-toolbar`） | 由 initialization script 注入样式或使用窗口配置，不修改 `src/desktop.css`。 |

Tauri 实现验收时至少应补充/保持以下回归：
- `src/main.tsx` 首次求值即识别桌面模式（加载 `Desktop` 并加 `desktop` class），托盘页加载 `TrayPanel`；
- §2.2、§3.2 所有方法与返回/错误文本逐项对照；
- `src/lib/window-state.test.ts` 全部用例（多屏 80×40 重叠与 clamp）在 Rust/壳层复刻；
- 托盘面板定位、350ms 防抖、`resize` 220/240 clamp、失焦隐藏（DevTools 例外）；
- 关闭隐藏到托盘、隐藏提示仅一次、单实例第二实例唤起、Dock `activate`、退出清理；
- 菜单快捷键（`CmdOrCtrl+,`、`CmdOrCtrl+Alt+S`、`CmdOrCtrl+R`、`CmdOrCtrl+1..7`、缩放、全屏）与登录项开关；
- 三类通知的点击行为（库存打开 URL 并显示主窗口、车况告警显示主窗口、隐藏提示无点击回调）。

**例外流程**：若 Tauri 无法在不改 React 的前提下满足本契约，必须提交 ADR 记录原因、最小改动范围与回归测试；未经批准不得修改 `src/` 或 `apps/web/`。
