# ADR 0012：D5 Tauri identifier、userData 路径与数据目录迁移

> 原型目录 `poc/tauri-poc` 已从主线移除；文中引用的原型文件见 Git 历史（提交 `b059be8`）。

> 决策：D5（Tauri identifier 与 userData 路径 / Electron → Tauri 迁移） · 状态基线：`feat/tauri-poc @ 6929cbf` + Phase 2 POC 证据（round-4 更新，`generated_at_utc: 2026-12-25T03:09:36Z`；round-3 全量重跑证据保留；矩阵 PASS 19 / PENDING_USER 9 / FAIL 42 / BLOCKED 0） · 日期：2026-12-24

## Status（状态）

**Proposed（草案，未裁决）**。建议正式采用 identifier `local.niomate.app`（与 Electron `build.appId` / 稳定 designated requirement 一致）；Electron 实际 userData 目录名、打包 `.app` 的 `app_data_dir()` 与 WKWebView 根目录仍待实测；POC 当前 identifier 为 `local.niomate.tauri-poc`，未打包二进制只产生 WKWebView 数据目录 `~/Library/WebKit/nio-mate-tauri-poc/`；round 3 经 `get_status.app.identity_paths` **只读**解析出 dev 二进制的 `app_data_dir = ~/Library/Application Support/local.niomate.tauri-poc`（`exists=false`，未创建/未写入）；打包 `.app` 的 `app_data_dir()`、Electron userData 与最终 identifier `local.niomate.app` 仍未实测；F7 迁移与双写守卫未实现 / 未测。D5 在 `evidence/results.json` 中保持 **FAIL**。

## Context（背景）

- 迁移计划 §13 D5：验证能否保留 `local.niomate.app`；写一次性迁移；截止 Phase 2。§7.4 要求暂存式迁移事务（**不得**沿用 Electron `migrateLegacyUserData()` 的“`config.env` 存在即返回”门控——中断后会永久跳过其余项）、双目录状态标记与降级路径、以及“升级 → Tauri 写新数据 → 回滚 Electron → 再升级 Tauri”的测试；§3.5 要求一个数据目录只允许一个写者，禁止 Electron / Docker / CLI 同时写同一目录。
- `notes/desktop-spec.md` §7.1 / §7.2：Electron 身份与路径（`app.getPath("userData")`；打包后通常为 `~/Library/Application Support/nio-mate/` 或 `~/Library/Application Support/NIO Mate/`，开发与打包可能不同，**必须记录实际目录，不得假设**）；Tauri v2 `app_data_dir()` 在 macOS 由 bundle identifier 推导（期望 `~/Library/Application Support/local.niomate.app`），须实测 dev 与 bundled；WKWebView 数据存储期望在 `~/Library/WebKit/<bundle-id>/WebsiteDataStore/<UUID>/`，HTTP storage 在 `~/Library/HTTPStorages/<bundle-id>/`（须验证，不依赖其迁移）；Electron `Partitions/` 与 WKWebView store 不共享 cookie，升级可能需一次重新登录（或 token 注入）。
- §8 D5 验收：签名 app 中验证 bundle identifier；记录 dev 与打包 userData 路径；F7 迁移演练通过；Electron/Tauri 写守卫文档化。§8 F7 行给出迁移来源 / 项 / 标记 / 降级验收。
- POC 现状（`poc/tauri-poc/`）：`tauri.conf.json` 为 `identifier: "local.niomate.tauri-poc"`、`productName: "NIO Mate Tauri POC"`、`version: "0.1.0"`、`bundle.active: false`；纯 cargo 二进制无 `.app` / Info.plist；POC 源码**只读解析**但不创建、不写入任何 userData 目录：`state.rs::app_identity_paths()` 调用 `tauri::path::PathResolver`（`app_data_dir` / `app_local_data_dir` / `app_config_dir` / `app_cache_dir` / `app_log_dir` / `home_dir`）与 `std::env::current_exe()`，仅在 `get_status.app.identity_paths` 中报告解析路径与 `exists`（autotest 只写 `POC_EVIDENCE_DIR` 证据）；`evidence/ui-commands.json`（round 4 刷新，10/10）记录 `identifier: local.niomate.tauri-poc` 与 dev 路径（见 §2 路径表）。两个固定 store UUID 已验证（`cargo test`：`cookie::tests::fixed_store_identifiers_are_frozen`）。
- 本机只读观测（2026-12-24，命令 `ls` / `find`）：
  - `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/{79792360-8720-5926-ae16-02009e82ee7a,2b95be6d-e324-5849-a95d-f0608c4c837b}/` 存在；`~/Library/WebKit/nio-mate-tauri-poc/WebsiteData/` 存在；
  - `~/Library/Caches/nio-mate-tauri-poc/WebKit/` 存在（AlternativeServices / CacheStorage / HSTS / NetworkCache）；
  - `~/Library/Application Support/` 下与 NIO 相关的只有 `nio-dash-plus/`（含 `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`data/`、`profiles/`、`Partitions/nio-plus-account/`、`Partitions/nio-plus-alternate/`），**没有** `nio-mate/`、`NIO Mate/` 或 `local.niomate.tauri-poc/`；
  - `~/Library/HTTPStorages/` 无 NIO 项；`~/Library/Preferences/local.niodash.plus.plist` 存在。

## Decision（决策）

### 1. Identifier：正式采用 `local.niomate.app`

- 正式 Tauri identifier 建议 **`local.niomate.app`**：与 Electron `package.json` 的 `build.appId` 及 `scripts/sign-mac.mjs` 的稳定 designated requirement（`=designated => identifier "local.niomate.app"`）一致，可保持 bundle 身份与后续签名身份连续。
- POC 的 `local.niomate.tauri-poc` 仅用于与 Electron 共存时避免冲突；**不得**带入 Phase 5 发布。
- 正式 `productName: "NIO Mate"`、`version` 与 D4 一致（见 [ADR 0011](0011-d4-macos-release-packaging.md)）。
- **共存风险（待实测）**：`local.niomate.app` 与 Electron 应用（`appId: local.niomate.app`、`productName: NIO Mate`）共享同一 bundle identifier / 应用名，意味着 LaunchServices、单实例、通知、偏好设置域名、签名 requirement 等身份重合；两应用共存 / 回滚期间需要写守卫与启动互斥（见 §5）。是否保留同一 identifier 还是为 Tauri 使用新 identifier 并迁移，是打包闸门（G-D5）的待决项；**建议保留**以维持签名与身份连续，但需实测 Electron 实际 userData 目录与共存行为后再确认。

### 2. 路径（已观测 vs 期望 vs 待验证）

| 项 | 路径 | 状态 / 来源 |
|---|---|---|
| Electron userData | `app.getPath("userData")`；候选 `~/Library/Application Support/nio-mate/`（`README.md`、迁移计划 §2.3、`docs/contracts/files.md` §1.1）或 `~/Library/Application Support/NIO Mate/`（spec §7.1 指出打包 / 开发名称可能不同） | **未实测**；本机两者都不存在，只有旧版 `nio-dash-plus/`；需在 Electron dev 与打包构建中记录实际值 |
| Electron 分区 | `<userData>/Partitions/nio-plus-account/`、`<userData>/Partitions/nio-plus-alternate/`（`persist:nio-plus-account` / `persist:nio-plus-alternate`，`electron/nio-account.ts:88`） | 本机 `~/Library/Application Support/nio-dash-plus/Partitions/` 观测到同名目录（旧版 Electron）；Electron 主应用路径待实测 |
| Electron 文件 | `<userData>/config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data/`、`profiles/` | `electron/main.ts#getUserPaths`、`electron/nio-account.ts`、`files.md` §1.2 |
| Tauri `app_data_dir()`（未打包 dev 二进制） | 实测解析值 `~/Library/Application Support/local.niomate.tauri-poc`（`exists=false`，未创建）；`app_local_data_dir` / `app_config_dir` 相同；`app_cache_dir = ~/Library/Caches/local.niomate.tauri-poc`（exists=false）；`app_log_dir = ~/Library/Logs/local.niomate.tauri-poc`（exists=false） | **已只读实测**（round 3/4，`ui-commands` 10/10 `identity_paths_resolved_readonly`，`evidence/logs/ui-commands.stdout.json`）；解析来自 `tauri::path::PathResolver` + `std::env::current_exe`，未创建任何目录 |
| Tauri `app_data_dir()`（打包 `.app`） | 期望 `~/Library/Application Support/local.niomate.app`（由 identifier 推导） | **未实测**；POC 无 `.app` bundle；需在打包 `.app` 中实测 |
| POC WKWebView store | `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/79792360-8720-5926-ae16-02009e82ee7a/` 与 `.../2b95be6d-e324-5849-a95d-f0608c4c837b/` | **已观测**（本机目录 + `README.md` §4 + `REPORT.md` §2）；根目录名为可执行文件名 `nio-mate-tauri-poc`，**不是** identifier `local.niomate.tauri-poc`；根目录命名机制在 POC 证据中无说明（开放问题） |
| 打包 `.app` WKWebView store | 期望 `~/Library/WebKit/local.niomate.app/WebsiteDataStore/<uuid>/`（spec §7.2） | **未实测**；需在打包并签名 `.app` 中验证（可能由 `CFBundleIdentifier` 决定，但不得假设） |
| HTTP storage | `~/Library/HTTPStorages/<bundle-id>/` | 本机无 NIO 项；未实测 |
| POC 缓存 | `~/Library/Caches/nio-mate-tauri-poc/WebKit/` | 已观测；可清理，不迁移 |

- 固定 store UUID 保持冻结（`src/cookie.rs`）：A `79792360-8720-5926-ae16-02009e82ee7a`（UUIDv5(NAMESPACE_DNS, `nio-mate.account`)）、B `2b95be6d-e324-5849-a95d-f0608c4c837b`（UUIDv5(NAMESPACE_DNS, `nio-mate.alternate`)）；任何更改都会丢失已登录 cookie。
- **结论**：迁移目标目录以打包 `.app` 实测的 `app_data_dir()` 为准（预期 `~/Library/Application Support/local.niomate.app`）；WKWebView 数据目录不参与迁移（见 §3）。

### 3. WKWebView 数据与 Electron 分区不共享；一次重新登录或 token 注入

- Electron 分区使用 Chromium 的 `Partitions/nio-plus-account/`、`Partitions/nio-plus-alternate/`（`Cookies` SQLite、`Local Storage`、`Network` 等）；Tauri 使用 `WKWebsiteDataStore(forIdentifier:)` 的独立 store。两者格式与存储引擎不同，**不能直接读取或复制**。
- Electron → Tauri 升级后：
  - `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data/`、`profiles/` 可迁移（同格式、同密钥，见 `docs/contracts/session-format.md`）；
  - **官网会话 cookie 不在迁移项内**：首次启动 Tauri 时需用户重新登录一次，或由 `SavedLogin.token` 经 `seedSiteCookie` / `inject_token` 注入 `WKHTTPCookieStore` 免重登（R9；POC 自动注入 PASS，真实站点 token 注入登录 PENDING_USER；注入 cookie 非 HttpOnly，与 Electron `seedSiteCookie` 一致）。
  - 不得尝试解析 / 导入 Electron Chromium cookie 数据库（格式不兼容、可能加密、易损坏）；也不得把 Electron `Partitions/` 复制到 WKWebView 目录。
  - 首次升级 UX：明确提示“已迁移配置与历史，官网会话需要重新登录一次”（或自动尝试 token 注入后回退到提示）；文案需在 Phase 5 冻结。
  - Electron `Partitions/` 在回滚时仍需保留（不删除），以便 Electron 回滚后旧会话仍可用；直到确认不再回滚再清理。

### 4. 迁移事务（F7，Phase 5 实现；当前未实现 / 未测）

- 在 `nio-mated` / 核心进程创建任何文件或打开 SQLite 之前执行；**不得**沿用 Electron `migrateLegacyUserData()` 的“目标已有 `config.env` 即返回”门控（中断后会永久跳过其余项）。
- 来源候选（按优先级）：`~/Library/Application Support/nio-mate`、`~/Library/Application Support/NIO Mate`（实际值以 G-D5 实测为准）、旧 `~/Library/Application Support/nio-dash-plus`（与 Electron 现有 legacy 迁移一致）；仅当目标不存在有效迁移标记 / 数据时才迁移。
- 目标：`~/Library/Application Support/local.niomate.app`（打包 `.app` 实测确认）。
- 迁移项：`config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`window-state.json`、`data/`（含 `nio-mate.db`、`-wal`、`-shm` 或 `VACUUM INTO` 快照）、`profiles/`（含 `vehicle-photos/`）；权限 `0700` 目录 / `0600` 敏感文件；不迁移 `Partitions/`、缓存、日志。
- 步骤：
  1. **单写者确认**：检测 Electron 是否在运行 / 持有写锁（见 §5）；不满足则拒绝迁移并提示关闭 Electron。
  2. **预检与 dry-run**：只读扫描来源与目标，列出将迁移项、大小、跳过项、冲突项；不写入（`--dry-run` 或启动前检查模式）。
  3. **备份**：在目标目录或独立备份位置保存来源关键文件快照（至少 `config.env`、`nio-session.enc`、`session.key`、`login-device.json`、`data/nio-mate.db*`、`profiles/` 关键 JSON；完整 SQLite 用 `VACUUM INTO` 或停写者三件套，见 `files.md` §8、[ADR 0006](0006-d10-backup-scope.md)）；备份命名带时间戳并保持 `0600`；备份失败则中止迁移。
  4. **暂存复制**：复制到目标同卷临时目录（如 `<userData>/.migration-v1.tmp-<pid>`）；SQLite 使用 online backup / `VACUUM INTO` 或停写者同一时刻复制三件套；校验：`session.key` 与 `nio-session.enc` 必须成对且能解密验证（`decryptLocal` 语义；key 缺失 / 损坏按 `session-format.md` §4 报错，**不得静默重建 key**）；JSON 解析校验；权限收紧。
  5. **完成标记**：写入 `<target>/.migration-v1.done`（含时间、来源路径、项清单、版本、校验摘要；不含 token / 密钥明文）。
  6. **原子提交**：临时目录原子 rename 到目标（或逐项原子 rename）；失败清理临时目录，保留来源不变，可重试。
  7. **回滚**：Tauri 写新数据后回滚 Electron——Electron 目录仍保留旧数据；若 Tauri 已产生新数据，Electron 看不到升级后的数据。降级路径：明确警告“降级后看不到升级后的数据”，或提供从 Tauri 目录导出 / 复制回 Electron 目录的工具（需同时校验 schema 版本与 key）；不得让两个应用同时写同一目录。测试须覆盖“升级 → Tauri 写新数据 → 回滚 Electron → 再升级 Tauri”。
  8. **跳过**：`NIO_SKIP_LEGACY_MIGRATION=1` 跳过迁移（与 Electron 现有开关一致）。
- 目标行为差异提示：Electron `loadOrCreateLocalKey` 在 key 缺失 / 损坏时会静默重建；`session-format.md` §4 的冻结目标行为是报错并保留密文 / key。迁移实现应遵循冻结目标行为，不静默重建。

### 5. 共存期单写者守卫（Electron vs Tauri）

- 背景：Electron 与 Tauri 是不同可执行 / bundle，单实例锁（Electron `requestSingleInstanceLock` / Tauri single-instance）只能阻止同一应用重复启动，**不能**阻止两者先后运行（迁移计划 §7.4）。
- 建议守卫（Phase 5 实现，F7 / F5 联动）：
  1. **目录状态 / 版本标记**：在两个目录各写状态文件（如 `<dir>/.writer-state.json`：`{ app: "electron" | "tauri", schemaVersion, dataVersion, startedAt, pid }`）；每次写数据前更新 / 校验；若检测到另一应用写入的更高版本标记，则拒绝写（只读或提示退出 / 选择覆盖）。
  2. **跨应用锁**：启动时获取跨进程锁（如目标目录旁 `.nio-mate.lock` 文件锁 / `flock`，或锁目录）；持有期间另一应用拒绝启动写入模式（提示“请先退出另一版本”）；崩溃残留锁需带 pid / 时间并可安全接管。
  3. **Schema 版本检查**：打开 `nio-mate.db` 前读取 `PRAGMA user_version`；`> SCHEMA_VERSION` 时拒绝降级（与 `scripts/analytics-store.ts` 现有行为一致）；JSON 文件 / 迁移标记带版本号，未知更高版本拒绝写。
  4. **启动顺序**：单实例锁 → 跨应用锁 / 状态检查 → 迁移（含 dry-run 预检）→ 绑定本地端口 → 等待 `/health` → 创建隐藏登录 WebView → 主窗口（迁移计划 §3.3）。
  5. **双写禁止**：一个数据目录只允许一个写者（迁移计划 §3.5）；Electron 与 Tauri 不得同时写 `nio-mate.db`、`config.env`、`nio-session.enc` 等。
- 当前 POC 未实现任何锁 / 状态标记 / 迁移；D5 保持 FAIL。

### 6. Identifier 切换时机

- 切换在 **Phase 5 打包并签名 `.app` 时一次完成**：把 `tauri.conf.json` 的 `identifier` 改为 `local.niomate.app`、`productName` 改为 `NIO Mate`、`version` 与 Electron 对齐，并启用 bundle；在此之前 POC 继续使用 `local.niomate.tauri-poc`，避免与 Electron 身份 / 数据目录冲突。
- 切换前必须实测：打包 `.app` 的 `CFBundleIdentifier`、`app_data_dir()`、WKWebView 数据目录根名、Electron 实际 userData 目录名；若发现 identifier 与 Electron 冲突导致无法共存（LaunchServices / 通知 / 单实例 / 偏好设置），需回到本 ADR 重新裁决（可能为 Tauri 采用独立 identifier 并迁移）。
- 不得在未打包 / 未验证时把 POC 的 identifier 改为正式值后继续使用同一台机器上的现有 POC store（会改变 WKWebView 根目录名，丢失 POC 测试 cookie；测试数据可丢弃，但需记录）。

### 7. 决策选项

| 选项 | 内容 | 优点 | 代价 / 风险 | 适用 |
|---|---|---|---|---|
| A（建议） | 正式 identifier `local.niomate.app`；迁移配置 / 会话文件 / 数据；官网 cookie 不迁移（一次重登或 token 注入）；暂存式事务 + 双写守卫 + 备份 + 回滚 | 保持身份连续；数据完整迁移；cookie 语义诚实 | 与 Electron 共享 identifier 的共存风险需实测；需实现 F7 / 守卫；首次升级需重登或 token 注入 | 对外发布 |
| B | Tauri 使用新 identifier（如 `local.niomate.tauri`），与 Electron 独立身份，迁移数据目录 | 共存隔离清晰 | 签名身份不连续（新 bundle id）；仍需迁移与守卫；偏离迁移计划建议 | 若 A 的共存冲突无法解决 |
| C | 不迁移，仅全新安装 | 最简单 | 用户丢失配置 / 会话 / 历史；违背 §7.4 与 F7 | 不推荐（仅可用于明确放弃旧数据的新用户） |

### 8. 待决闸门（G-D5，转 Accepted 前必须完成）

1. **Electron 实际 userData 实测**：在 Electron dev（`npm run electron:dev`）与打包构建（`npm run electron:pack`）中记录 `app.getPath("userData")`、`app.getName()`、`Partitions/` 路径；确认 `nio-mate` vs `NIO Mate` vs `nio-dash-plus`。
2. **打包 `.app` 路径实测**：`CFBundleIdentifier: local.niomate.app`；`app_data_dir()`（期望 `~/Library/Application Support/local.niomate.app`）；WKWebView store 根目录（期望 `~/Library/WebKit/local.niomate.app/WebsiteDataStore/<uuid>/`）；`~/Library/HTTPStorages/`；缓存目录。
3. **F7 迁移实现与演练**：dry-run、备份、暂存复制、key + 密文校验、完成标记、原子 rename、中断重试、权限 `0700`/`0600`、`NIO_SKIP_LEGACY_MIGRATION=1`、legacy `nio-dash-plus` 与 `nio-mate` 两种来源。
4. **双写守卫与降级测试**：跨应用锁 / 状态标记 / schema 版本检查；升级 → Tauri 写新数据 → 回滚 Electron → 再升级 Tauri。
5. **首次升级登录体验**：真实 token 注入（R9）是否可行；不可行时重新登录提示文案；Electron `Partitions/` 保留策略。
6. **Identifier 共存验证**：同一 Mac 上 Electron 与 Tauri（同为 `local.niomate.app` / `NIO Mate`）的 LaunchServices、通知、单实例、Dock、偏好设置域名行为；若冲突按选项 B 重新裁决。

### 9. 证据缺口（当前）

- 未打包 dev 二进制的 `app_data_dir` 等路径已只读解析（`~/Library/Application Support/local.niomate.tauri-poc`，`exists=false`，未创建；`identity_paths_resolved_readonly`，round 3）；无打包 `.app` 的 userData / WKWebView 路径证据（打包 `.app` 的 `app_data_dir()` 期望 `~/Library/Application Support/local.niomate.app`，未实测）。
- Electron 主应用实际 userData 未记录；本机只有旧版 `nio-dash-plus/`；`docs/contracts/files.md` §1.1、`README.md`、迁移计划 §2.3 的 `nio-mate` 路径为文档说明，非实测。
- 无 F7 迁移代码 / 标记 / 锁 / 降级测试（`results.json` F7 FAIL）；R9 已于 2026-12-25 复验 PASS（真实 token 注入，`access_token` 字段）。
- 仅 macOS 27 arm64、单用户环境观测。

## Consequences（影响）

- 在 G-D5 完成前，D5 在 `results.json` 保持 **FAIL**；不得把 POC identifier 或未打包的 WKWebView 路径当作正式发布路径。
- 若选择选项 A：Phase 5 发布需要同时实现 F7 暂存式迁移、双写守卫、降级测试与首次升级重登 / token 注入提示；迁移前必须备份，且 `session.key` 与 `nio-session.enc` 成对处理，不得静默重建 key。
- 官网会话在 Electron → Tauri 升级后不迁移；用户至少需要重新登录一次（除非 R9 真实 token 注入验证通过）。这是用户可见的升级体验变化，必须在发布说明与界面提示中写明。
- 保留 `local.niomate.app` 与 Electron 共享身份便于签名连续与回滚，但要求两应用严格互斥写入同一数据目录；若共存冲突无法解决，需按选项 B 改用独立 identifier 并重新评估迁移与签名。
- POC 的 WKWebView 根目录 `~/Library/WebKit/nio-mate-tauri-poc/` 与 identifier `local.niomate.tauri-poc` 不一致；正式 identifier 切换后根目录名必须实测，不得沿用假设。
- 本 ADR 转 Accepted 时须同步更新 `docs/contracts/README.md` 决策表、迁移计划 §13 D5、`poc/tauri-poc/REPORT.md`、`evidence/results.json` 的 D5 / F7 行与 `poc/tauri-poc/README.md` 的路径说明。

## Related（关联）

- [ADR 0008：D1 桌面登录架构](0008-d1-desktop-login.md)
- [ADR 0009：D2 桌面前端 origin](0009-d2-desktop-origin.md)
- [ADR 0010：D1 Chromium sidecar 预算](0010-d1-chromium-sidecar-budget.md)
- [ADR 0011：D4 macOS 发布打包、签名与公证](0011-d4-macos-release-packaging.md)
- [ADR 0006：D10 备份范围](0006-d10-backup-scope.md)
- `poc/tauri-poc/notes/desktop-spec.md`（§7.1/§7.2 身份与路径、§8 D5/F7、§9.5 迁移）
- [files.md](../contracts/files.md)（§1 基础路径与目录布局、§8 完整 SQLite 快照与迁移回滚）
- [session-format.md](../contracts/session-format.md)（§2 Electron envelope、§4 密钥缺失 / 损坏行为矩阵）
- `poc/tauri-poc/REPORT.md`（§2 固定标识、§4 D5、§7.1 未打包 / 未签名、§8 下一步）
- `poc/tauri-poc/evidence/results.json`、`evidence/ui-commands.json`、`evidence/logs/ui-commands.stdout.json`（`identity_paths`）、`evidence/verification/logs/cargo-test.log`
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§2.3、§3.5、§5 Phase 2、§7.4 数据目录迁移、§13 D5）
- 只读参照：`package.json`、`electron/main.ts`、`electron/nio-account.ts`、`scripts/local-crypto.ts`、`scripts/sign-mac.mjs`
