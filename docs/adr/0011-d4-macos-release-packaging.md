# ADR 0011：D4 macOS 发布打包、签名与公证

> 原型目录 `poc/tauri-poc` 已从主线移除；文中引用的原型文件见 Git 历史（提交 `a419701`）。

> 决策：D4（平台范围与发布方式：macOS 打包 / 签名 / 公证 / 自动更新） · 状态基线：`feat/tauri-poc @ 6929cbf` + Phase 2 POC 证据（round-4 更新，`generated_at_utc: 2026-12-25T03:09:36Z`；矩阵 PASS 19 / PENDING_USER 9 / FAIL 42 / BLOCKED 0） · 日期：2026-12-24

## Status（状态）

**Proposed（草案，未裁决）**。建议范围（仅 macOS；`productName: NIO Mate`；category `public.app-category.utilities`；对外分发采用 Developer ID + hardened runtime + 公证 + stapling；自动更新 D12 延后）等待下方打包闸门（G-D4）完成后裁决。当前 POC 是纯 cargo 构建的裸二进制，没有 `.app` / Info.plist / `.icns` / codesign / 公证；D4 在 `evidence/results.json` 中保持 **FAIL**。

2026-12-26：项目没有 Apple 开发者账号，暂不做 Developer ID 签名与公证。发布包沿用 ad hoc 签名，只在 GitHub 的 README 提示使用者如何放行，应用内不加提示。

2027-01-01：维护者决定支持 Intel Mac。发布包改为 Apple 芯片和 Intel 通用的一个 DMG，取代下文的“arm64 先行”。

## Context（背景）

- 迁移计划 §13 D4：平台范围与发布方式；建议先 macOS，Windows / Linux 单独立项；发布要求决定是否公证 / 更新；截止点 Phase 2。§7.5 要求：保持 `productName: NIO Mate`、`version`、icon、`public.app-category.utilities`；identifier 待定（D5）；现有 `scripts/sign-mac.mjs` 为 ad-hoc 签名 + 稳定 designated requirement，无公证、无自动更新；自动更新为独立决策 D12（截止 Phase 5）。
- `notes/desktop-spec.md` §8 D4 验收：平台范围文档化；签名构建可通过 `codesign --verify --deep --strict`；记录决策与公证状态。§8 G5 S3 已为 sidecar 分支定义签名 / 公证布局（嵌套 helpers 单独签名、hardened runtime、`codesign --verify --deep --strict`、公证 / stapling、稳定 designated requirement 或 Developer ID 计划）。
- 现有 Electron 发布形态（只读参照 `package.json`、`scripts/sign-mac.mjs`）：`build.appId: "local.niomate.app"`、`productName: "NIO Mate"`、`version: "2.0.0"`、`mac.icon: "electron/app.icns"`、`mac.category: "public.app-category.utilities"`、`mac.target: "dir"`、`mac.sign: "./scripts/sign-mac.mjs"`。`sign-mac.mjs` 先 `codesign --force --deep --sign - --timestamp=none <app>`，再以 `--identifier local.niomate.app --requirements '=designated => identifier "local.niomate.app"'` 签主 bundle，最后 `codesign --verify --deep --strict`；无公证、无 hardened runtime、无更新器。
- Phase 2 POC（`poc/tauri-poc/`）：`tauri.conf.json` 为 `bundle.active: false`、`productName: "NIO Mate Tauri POC"`、`version: "0.1.0"`、`identifier: "local.niomate.tauri-poc"`、`bundle.icon` 仅 3 个 PNG（`icons/icon.png` 64×64、`icons/32x32.png`、`icons/128x128.png`）、`bundle.macOS.minimumSystemVersion: "14.0"`；`Cargo.toml` 包名 `nio-mate-tauri-poc`。本机无 Tauri CLI、无 Xcode（仅 Command Line Tools）、无 Developer ID Application 证书。
- 平台范围：迁移计划 §7.5 明确当前仅 macOS；Windows / Linux 需单独立项（Linux WebKitGTK 与登录行为差异大）。
- 若 D1 选择 Chromium sidecar（见 [ADR 0008](0008-d1-desktop-login.md)、[ADR 0010](0010-d1-chromium-sidecar-budget.md)）：Tauri `externalBin` 只支持单可执行文件，`Chromium.app` + helpers + framework 必须作为 Tauri resources 打包，并在 bundle 内以同一 Team ID 嵌套优先签名 / 公证（`notes/sidecar-budget.md` §7.6）。

## Decision（决策）

### 1. 平台范围与正式身份（建议，待打包闸门确认）

- **平台范围：仅 macOS（arm64 先行）**。Windows / Linux 不在本阶段范围，需新 ADR；最低系统版本 `14.0`（`WKWebsiteDataStore.dataStoreForIdentifier:` 要求；POC 在低于 14 时拒绝打开登录窗口，代码位于 `src/login.rs`，本机 macOS 27 未执行 <14 分支）。
- 正式构建身份：`productName: "NIO Mate"`、`version` 沿用 Electron 的语义化版本（当前 `2.0.0`，Phase 5 起点）、`identifier: "local.niomate.app"`（D5，见 [ADR 0012](0012-d5-identifier-datadir-migration.md)）、`bundle.macOS.minimumSystemVersion: "14.0"`。
- 图标：正式 `.app` 使用 `.icns`（Electron 现有 `electron/app.icns` 可作来源，需确认 Tauri bundler / 手工 bundle 的 icon 配置与尺寸）；POC 的 3 个 PNG 仅满足 `generate_context!`，不是发布图标。
- Category：`public.app-category.utilities`（Info.plist `LSApplicationCategoryType`），与 Electron 一致。
- **`LSUIElement` / 托盘语义**：Electron 是常规前台应用（Dock 图标、应用菜单、`window-all-closed` no-op、关闭隐藏到托盘、`activate` 重开主窗口、Cmd+Tab 可切换）；POC 未打包二进制的 `skip_taskbar` 在 macOS 为 no-op、有 Dock 图标（`notes/build-tray.md` §1）。因此：
  - **建议不设置 `LSUIElement=true`**。`LSUIElement` 会把应用变为 accessory（无 Dock 图标、无菜单栏菜单），会破坏 Electron 对等的 Dock 激活、应用菜单快捷键（F3）、Cmd+Tab 与 `activate` 语义。
  - 若未来要改为纯菜单栏 accessory 应用，需单独 ADR，并实现 activation policy、菜单与激活语义的等价替代。
  - `LSUIElement` 当前无实测证据（POC 无 Info.plist）；是否写入及实际行为列为打包闸门验证项。

### 2. POC 现状：为什么没有 `.app`（事实）

| 项 | 现状 | 证据 |
|---|---|---|
| 构建方式 | `cargo build` / `cargo build --release --features custom-protocol`，纯 cargo；无 Tauri CLI | `evidence/verification/logs/cargo-build.log`、`cargo-release-build.log` |
| 产物 | 裸可执行文件：debug `target/debug/nio-mate-tauri-poc` **33,378,512 bytes**；release `target/release/nio-mate-tauri-poc` **13,977,328 bytes**（round-4 重建，mtime 2026-12-24T21:13:40Z / 21:13:55Z = 2026-12-25 05:13 本地时间，rustc/cargo 1.100.1；`cargo test` 35 passed）；无 `.app`、Info.plist、`.icns` | `REPORT.md` §1；`evidence/verification/logs/environment.log`（refreshed 2026-12-25T03:09:36Z）记录相同大小；较早轮次的旧构建数字已过时（历史值见 `notes/build-core.md` §5 的历史标注） |
| 配置 | `bundle.active: false`；`bundle.icon` 仅 PNG；`productName` / `identifier` 为 POC 值 | `tauri.conf.json` |
| 签名 / 公证 | POC 应用本身未运行 `codesign` / `notarytool` / `spctl`；`evidence/` 中的 `codesign` 记录只来自 sidecar 的 Chromium 副本 | `evidence/sidecar-budget.json`、`evidence/verification/sidecar-budget-rerun.json`；`README.md` §3 |
| 运行形态影响 | 无 Info.plist → 无 `CFBundleIdentifier` / `LSApplicationCategoryType` / `LSUIElement`；WKWebView 数据目录按可执行文件名落在 `~/Library/WebKit/nio-mate-tauri-poc/`（见 ADR 0012） | `README.md` §4；本机目录观测 |

### 3. 签名、hardened runtime 与公证（建议）

- **本地 / 自建（ad-hoc）**：可移植 `scripts/sign-mac.mjs` 的等价 post-sign 步骤（`--deep` + 主 bundle 稳定 designated requirement `=designated => identifier "local.niomate.app"`），用于本机 / 自建构建。但 `spctl` 会拒绝 ad-hoc；ad-hoc + hardened runtime 在嵌套 framework 场景下因 library validation（Team ID 不同）启动失败（sidecar 实测，见 [ADR 0010](0010-d1-chromium-sidecar-budget.md)）。ad-hoc 只能在发布说明中明确为“仅本机 / 自建使用”。
- **对外分发**：必须取得 Apple Developer Program 与 **Developer ID Application** 证书（Team ID），并执行：
  1. 对 `.app` 内全部嵌套可执行 / framework / helper 先签名，再签主 bundle；不得依赖 `--deep` 作为公证前提；若采用 sidecar，按 ADR 0010 / `notes/sidecar-budget.md` §7.6 的 13 项嵌套顺序 + Node 二进制 + 其他可执行文件。
  2. 全部使用同一 Team ID、`--options runtime`（hardened runtime）与安全时间戳；不添加 `com.apple.security.cs.disable-library-validation` 等放宽项（除非另立 ADR 记录理由与风险）。
  3. `codesign --verify --deep --strict` 通过；`codesign -dv --verbose=4` 与 `codesign -d --entitlements -` 留档（不含凭据）。
  4. `xcrun notarytool submit <zip|pkg|dmg> --wait`（app-specific password 或 API key；凭据不入库、不进日志、不进证据），成功后 `xcrun stapler staple <app>`；在干净机器上 `spctl --assess --type execute` 接受。
- 发布包形态（dmg / zip / pkg）与更新通道由 D12 决定；当前 Electron 仅 `target: dir`。
- **当前状态**：本机无 Developer ID Application 证书，公证 / Gatekeeper 分发验收为 **UNKNOWN**；D4 在证据补齐前不得标 PASS。

### 4. 自动更新：D12 明确延后（不在 D4 中引入）

- **决定**：自动更新（`tauri-plugin-updater`、更新签名密钥、更新通道 / 托管、差分与回滚策略）**延后到 D12 独立评估**（迁移计划 §13，截止 Phase 5），不随 D4 打包一起引入。
- **理由**：
  1. 迁移计划 §13 D12 原文：“独立评估；当前无更新机制，不因迁移引入风险”。现有 Electron 发布无自动更新（`package.json` 无 updater，`scripts/sign-mac.mjs` 无更新逻辑）。
  2. 自动更新需要独立安全设计：更新签名密钥（与 Developer ID 不同的一套密钥）、更新源 / 通道、失败回滚、以及与 D5 / F7 数据迁移和双写守卫的先后顺序；在打包 / 签名 / 公证本身尚未验证前引入会把两个未验证面叠加。
  3. 自动更新会改变发布节奏与数据目录 / schema 升级的耦合，需在 Phase 5 与 F7 迁移、降级路径一起裁决。
- **后果**：
  - 若 Phase 5 首版桌面发布前 D12 未裁决，则采用**手动更新**（用户下载新包覆盖安装，保留 `~/Library/Application Support/local.niomate.app` 与 WKWebView 数据）；发布说明须写明升级 / 降级方式。
  - 应用不得内建未经签名的更新检查或静默下载；不添加 updater 插件 / 权限 / capability，避免扩大 ACL 与网络出口。
  - 若 D12 后续选择自动更新，必须新增 ADR：记录更新签名密钥管理、更新通道、公证包的验证方式、回滚与数据迁移保护、Tauri updater 权限 / capability，以及“登录窗口不授予业务 capability、所有业务 invoke 被 ACL 拒绝”的约束不受影响（Tauri/wry 引导脚本仍会注入 `window.__TAURI_INTERNALS__`，见 `notes/desktop-spec.md` §1.2/§8 O4）。

### 5. Sidecar 签名 / 公证证据（引用 ADR 0010，不重复裁决）

- `evidence/sidecar-budget.json`（首测）与 `evidence/verification/sidecar-budget-rerun.json`（重测，`POC_SIDECAR_EVIDENCE`，exit 0）记录：
  - 13 项（4 dylibs、3 loose helpers、4 helper `.app`、framework、main `.app`）嵌套优先 ad-hoc 签名，`codesign --verify --deep --strict` rc 0；
  - 稳定 designated requirement `designated => identifier "local.niomate.app"` verify rc 0；
  - `spctl` rc 3（ad-hoc 被拒，符合预期）；
  - ad-hoc + `--options runtime` verify rc 0，但启动失败（library validation：`mapping process and mapped file (non-platform) have different Team IDs`）；
  - `notarization: { tested: false, status: "UNKNOWN" }`（无 Developer ID Application 证书；`notarytool` 未运行）。
- 该证据仅覆盖 **sidecar 的 Chromium 副本**，不是 Tauri 主应用的打包 / 签名 / 公证证据；主应用本身未打包、未签名。
- 若 D1 选择 sidecar，D4 发布流程必须同时覆盖主应用与 sidecar 资源，且 `Chromium.app` 不能作为 `externalBin`（见 ADR 0010 §2 项 3）。

### 6. 决策选项

| 选项 | 内容 | 优点 | 代价 / 风险 | 适用 |
|---|---|---|---|---|
| A（建议，对外分发） | Developer ID Application + hardened runtime + 公证 + stapling；正式 `.app` / dmg；手动更新（D12 延后） | 可被 Gatekeeper 接受，可分发给其他 Mac | 需 Apple Developer Program 与证书；需 Tauri CLI 或手工 bundle；公证流程尚未实测 | 对外发布 |
| B（本地 / 自建） | ad-hoc + 稳定 designated requirement（`local.niomate.app`）；无公证；`spctl` 拒绝 | 无需证书、可离线构建 | 仅本机可用；sidecar 场景 hardened runtime 与嵌套 framework 不兼容；cdhash 随重建变化（除非写稳定 requirement） | 自用 / 开发 / 内部验证 |
| C（过渡） | 保留 Electron 作为发布壳，Tauri 仅作验证 | 现有签名流程可用 | 与迁移目标冲突，不解决 D4；需新 ADR | 仅当 Tauri 打包 / 公证无法完成时 |

### 7. 待决闸门（G-D4，转 Accepted 前必须完成）

1. **生成并检查 `.app`**：Tauri CLI（锁定版本）或手工 bundle 脚本产出 `.app`；确认 `Info.plist` 含 `CFBundleIdentifier: local.niomate.app`、`CFBundleName` / `CFBundleDisplayName: NIO Mate`、`CFBundleShortVersionString`、`LSMinimumSystemVersion: 14.0`、`LSApplicationCategoryType: public.app-category.utilities`、`CFBundleIconFile` 指向 `.icns`；记录是否写入 `LSUIElement` 及依据。
2. **签名验证**：`codesign --verify --deep --strict` rc 0；`codesign -dv --verbose=4` 记录 identifier / Team ID / flags（hardened runtime）；`codesign -d --entitlements -` 记录 entitlements。
3. **公证 / Gatekeeper**：用 Developer ID Application 证书对发布包执行 `notarytool submit --wait` → `stapler staple` → 干净机器 `spctl --assess --type execute` 接受；记录提交 ID、状态与 stapler 结果（不含凭据）。
4. **打包后路径复验**（与 ADR 0012 联动）：签名 `.app` 中 `app_data_dir()` 实际值、WKWebView 数据目录（期望 `~/Library/WebKit/local.niomate.app/WebsiteDataStore/<uuid>/`）、`~/Library/HTTPStorages/` 与 `~/Library/Caches/` 路径；与未打包二进制路径对比。
5. **最低版本**：在 macOS 14 上运行打包后的 `.app`，确认登录窗口可用；在 <14 上确认拒绝 / 报错行为。
6. **无 Tauri CLI 时的构建方案**：决定引入 Tauri CLI（锁定版本）或手工 bundle 脚本（`cargo build --release` + 组装 `.app` + `codesign` + `notarytool`），并写入构建文档 / CI。
7. **图标**：确认 `.icns` 来源（`electron/app.icns`）与尺寸；替换 POC PNG。
8. **sidecar 联动**（若 D1 选 sidecar）：按 ADR 0010 §3 项 1–3 完成嵌套签名 + 公证 + 从捆绑资源运行。
9. **自动更新（D12）**：保持延后；若 Phase 5 需要自动更新，另立 ADR。

### 8. 确切缺失测量 / 未验证项

- POC 应用本身无 `.app` 打包、Info.plist、`.icns`、Tauri 应用 codesign、hardened runtime 启动、公证、stapling、`spctl`（全部未测）。
- 无 Tauri CLI / Xcode；无 Developer ID Application 证书。
- 未验证打包后 `LSUIElement` 行为、Dock / 菜单 / `activate` 语义、`.app` 下 `WKWebsiteDataStore` 根目录名、`~/Library/Application Support/local.niomate.app` 实际创建。
- 未验证 macOS 14 与 <14 行为（仅 macOS 27 实测）。
- 未验证 arm64 之外架构（x64 / Universal）；未测 dmg / zip / pkg 分发形态。

## Consequences（影响）

- 在 G-D4 完成前，D4 在 `results.json` 保持 **FAIL**；不得把纯 cargo 二进制称为“已签名 / 可发布”。
- 若选择选项 A：需要 Apple Developer Program 与 Developer ID Application 证书（Team ID）；发布流程必须同时覆盖主应用与（若采用的）sidecar 资源；凭据管理需独立安全流程。
- 若只能选选项 B：应用仅限本机 / 自建，其他 Mac 需用户绕过 Gatekeeper；`spctl` 拒绝必须在发布说明中写明。
- 自动更新延后意味着 Phase 5 首版为手动更新；升级 / 回滚与 D5 / F7 数据迁移测试必须覆盖“旧版本 → 新版本覆盖安装”和“降级”路径。
- 不设置 `LSUIElement=true` 保持了 Electron 的常规前台应用语义（Dock、菜单、Cmd+Tab）；若未来改为菜单栏应用需新 ADR。
- 本 ADR 转 Accepted 时须同步更新 `docs/contracts/README.md` 决策表、迁移计划 §13 D4、`poc/tauri-poc/REPORT.md`、`evidence/results.json` 的 D4 行与 `poc/tauri-poc/README.md` 的打包说明。

## Related（关联）

- [ADR 0008：D1 桌面登录架构](0008-d1-desktop-login.md)
- [ADR 0009：D2 桌面前端 origin](0009-d2-desktop-origin.md)
- [ADR 0010：D1 Chromium sidecar 预算](0010-d1-chromium-sidecar-budget.md)
- [ADR 0012：D5 identifier、userData 与数据目录迁移](0012-d5-identifier-datadir-migration.md)
- `poc/tauri-poc/notes/desktop-spec.md`（§1.5、§7、§8 D4/S3/F7）
- `poc/tauri-poc/notes/sidecar-budget.md`（§7 签名 / 公证要求）
- `poc/tauri-poc/REPORT.md`（§1 环境、§4 D4、§7.2 风险、§8 下一步）
- `poc/tauri-poc/evidence/results.json`、`evidence/sidecar-budget.json`、`evidence/verification/sidecar-budget-rerun.json`
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§5 Phase 2、§7.5 打包签名更新、§13 D4/D12）
- 只读参照：`package.json`、`scripts/sign-mac.mjs`、`electron/app.icns`
