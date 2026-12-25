# Phase 5：Electron → Tauri 桌面迁移报告

> 日期：2026-12-25
> 分支：`feat/tauri-phase5`
> 架构：桌面端 = Tauri v2 壳 + 本地监督 `nio-mated`（`127.0.0.1:17659`）+ 可选 Node sidecar（`127.0.0.1:17862`）；Docker 端 = 同一 `nio-mated` 服务端 + 容器卷。两端共享 Rust API、SQLite/JSON 与 React 前端。

## 1. 交付内容

| 模块 | 位置 | 说明 |
|---|---|---|
| Tauri 应用 | `src-tauri/` | v2 生产壳，identifier `local.niomate.app`，productName `NIO Mate`，macOS 14+ |
| 进程监督 | `src-tauri/src/supervisor.rs` | 启动/健康检查/退出清理 `nio-mated` + Node sidecar；优先 17659 / 17862，占用时自动回退 |
| 账户 bridge | `src-tauri/src/bridge.rs`、`commands.rs`、`shim_account.js` | 注入 `window.nioAccount`，调用 Tauri commands，翻译 Rust `/api/session` 为 React `AccountStatus` |
| 托盘 bridge | `src-tauri/src/shim_tray.js`、`commands.rs` | 注入 `window.nioTray`，面板操作经 Tauri commands 转发 |
| 托盘 + 面板 | `src-tauri/src/tray.rs` | 复用 Phase 2 POC：模板图标、左侧点击面板、350ms 防抖、失焦隐藏、work-area 定位、pop-up 层级与 vibrancy |
| 应用菜单 | `src-tauri/src/menu.rs` | 设置、登录时打开、切换边栏、刷新、页面快捷键 Cmd+1..8、全屏/窗口/编辑菜单 |
| 续期 provider | `src-tauri/src/renewal.rs`、`crates/nio-api/src/server.rs`、`crates/nio-mated/src/actions.rs` | 隐藏 WKWebView 加载 www.nio.cn 轮询 `nio-account-info`，刷新后经 `/api/renew/apply` 写回；无新凭据时回退为 token 校验；每 30s 检查 `nextAt` 自动续期 |
| 自启动 | `src-tauri/src/autostart.rs` | 写入/移除 `~/Library/LaunchAgents/local.niomate.app.plist`；`--hidden` 启动到托盘；菜单“登录时打开”复选 |
| 告警通知桥接 | `src-tauri/src/notifications.rs`、`scripts/desktop-notify.ts`、`apps/session/sidecar.ts` | sidecar 将库存/车况提醒写入 `desktop-notifications.json`，Tauri 轮询后调用系统通知中心；sidecar 额外评估 Rust 轮询产生的车况快照 |
| 登录窗口 | `src-tauri/src/commands.rs`、`src-tauri/dist/login.html` | 协议登录窗口（短信/密码 + 网易验证码），不授予业务 IPC |
| 窗口状态 | `src-tauri/src/window_state.rs` | Electron `window-state.json` 兼容读写与多屏 clamp |
| 数据迁移 | `src-tauri/src/migration.rs` | `nio-dash-plus` / Electron userData → Tauri app data；逐项合并、状态标记、Electron 会话 → Rust 二进制会话转换 |
| 单实例 | `src-tauri/src/single_instance.rs` | Unix socket 锁，二次启动唤起主窗口后退出 |
| 打包 | `scripts/build-tauri.mjs`、`scripts/bundle-tauri-app.mjs` | 编译 sidecar/protocol-login、组装 `.app`、Info.plist、ad-hoc codesign |
| 后端桌面适配 | `crates/nio-api/src/{guards,server,session}.rs`、`crates/nio-mated/src/{lib,workspace}.rs`、`apps/session/sidecar.ts` | 动态监听端口/绑定地址、`NIO_ENV_FILE` / `NIO_SIDECAR_ENV_FILE` 桌面配置路径、主窗口桌面请求头、车辆 `id` 暴露 |

## 2. 验证结果

| 检查 | 结果 | 证据 |
|---|---|---|
| Tauri crate 编译 | PASS | `cargo check -p nio-mate-desktop` |
| Release 构建 | PASS | `cargo build --release -p nio-mated -p nio-mate-desktop` |
| 桌面 crate 单测 | PASS 24/24 | `cargo test -p nio-mate-desktop`（迁移、窗口状态、托盘、续期、自启动、通知队列水位） |
| Rust workspace 全量回归 | PASS | `cargo test --workspace` 全通过（含 nio-api / nio-mated / nio-auth / nio-mate-desktop） |
| 前端测试 | PASS 226/226 | `npm test` |
| 环境变量契约 | PASS 8/8 | `node --import tsx --test scripts/env-contract.test.ts` |
| `.app` 组装 | PASS | `node scripts/bundle-tauri-app.mjs` → `release/NIO Mate.app` |
| ad-hoc 签名验证 | PASS | `codesign --verify --deep --strict` rc 0（无 Developer ID/公证） |
| 桌面冒烟（真实会话，最终 `.app`） | PASS | 主窗口显示 3 辆车 / ES9 48% / 288 km；`hasAccount=true`、`account_status` 返回正确车辆；面板 `hasTray=true` 且显示车辆、签到与 15 分钟前采样；退出码 0，无残留子进程 |
| 手动续期冒烟（真实会话） | PASS（回退路径） | 隐藏 WKWebView 注入 cookie 并加载 www.nio.cn；本次协议登录 token 未触发站点刷新，回退校验后返回 `loggedIn=true`、3 辆车、`message=官网暂未签发新凭据` |
| 登录静态资源 | PASS | `/login.html`、`/login.js`、`/login.css` 均 200（`nio-mated` 静态服务） |
| React 源码零改动 | PASS | `git diff origin/main -- src apps/web` 为空 |
| 单实例/窗口/托盘单测 | PASS | 窗口状态 clamp、350ms 防抖、Retina 定位、面板 101 层级/vibrancy 启动日志 |
| Docker soak | 进行中 | `nio-mate-login` 容器健康；72 小时记录未满（监控脚本按 5 分钟写入 `/tmp/nio-mate-soak.log`） |

## 3. §9.5 验收清单逐项

| 验收项 | 状态 | 说明 |
|---|---|---|
| React 桌面与 `apps/web` 功能/交互无回归 | PASS（自动化+冒烟） | React 源码零 diff；主窗口/托盘面板真实渲染验证；未做逐页人工回归 |
| API / 数据 / 文件契约测试 | PASS | Rust/Node 测试全过；Phase 5 新增后端适配有回归测试 |
| 旧用户升级：配置/SQLite/JSON/会话保留 | PASS（单测）；部分真实演练 | 迁移实现 + Electron 会话转换单测；未在本机用真实 Electron 安装目录做升级/回滚演练 |
| Docker 升级/备份/回滚/长时间运行 | 部分 | 既有 Phase 4 验证保持；72h soak 尚未完成 |
| Tauri 托盘/面板/菜单快捷键/通知/单实例/窗口记忆/隐藏到托盘/自启动/外部链接 | 部分 PASS | 托盘/面板/菜单快捷键/单实例/窗口记忆/隐藏到托盘/隐藏通知/外部链接/自启动/库存与车况告警通知已实现；通知点击跳转按 ADR 0013 降级为不回调 |
| 签名/公证/安装包 | 部分 | `.app` 已组装并 ad-hoc 签名；无 Developer ID，未公证 / Gatekeeper 分发验收 |
| 许可证与 NOTICE | PASS | 未改动许可证；沿用 AGPL-3.0-or-later + 原 MIT NOTICE |
| React 源码零改动 | PASS | `git diff origin/main -- src apps/web` 为空 |
| 多账号/多车升级隔离 | PASS（部分） | 冒烟验证 3 辆车与切换数据；迁移保留 `profiles/` 目录；多账号真实迁移未演练 |
| Tauri 登录/续期/reauth/Black-Box/seed cookie | 部分 PASS | 协议登录窗口已实现；桌面续期改为隐藏 WKWebView provider（不再依赖 Node/Chromium），`/api/renew/apply` 回写会话；协议登录 token 为不透明 token 时站点未签发新凭据，回退为 token 校验并保留会话 |
| 桌面降级测试（Electron→Tauri→回滚→再升级） | 未执行 | 需要真实 Electron 构建与用户目录；迁移代码按幂等/可恢复设计，留待发布前演练 |
| 72 小时稳定性/内存/FD soak | 未完成 | Docker 容器持续运行，监控记录继续累积；桌面端尚未做 72h soak |
| MQTT / Home Assistant discovery | N/A | Phase 4 未交付该可选项 |

## 4. 已知差距与后续动作

1. **续期真实站点刷新（高优先级）**：桌面端已改为隐藏 WKWebView provider + `/api/renew/apply`，不再走 Node/Chromium；但本次用协议登录 token 实测站点未轮换/延长 `nio-account-info`（回退为 token 校验，提示“官网暂未签发新凭据”）。需用真实官网登录会话复验 rotated/extended，并决定协议登录 token 的长期续期策略（协议 refresh 或到期重登）。
2. **自启动**：已通过 LaunchAgent plist + 菜单“登录时打开”实现（`--hidden` 启动到托盘）；真实注销/重启登录验收未做。
3. **告警通知点击跳转**：库存/车况通知已通过 sidecar 队列桥接到 Tauri 系统通知；点击打开看板/商品链接未实现（ADR 0013 降级）。
4. **Node 运行时**：`.app` 未内置 Node（Homebrew Node 动态库依赖多）；支持 `NIO_NODE_BIN` 指定独立 Node 或放入 `Contents/Resources/bin/node`。正式发布需决定 sidecar 运行时打包方案。
5. **签名/公证**：需 Developer ID + notarytool；当前只有 ad-hoc 签名，`spctl` 会拒绝。
6. **降级与真实升级演练**：用真实 Electron userData 执行“Electron → Tauri → Electron → Tauri”并验证 `config.env`、`data/`、`profiles/`、会话与窗口状态。
7. **72h soak**：继续 Docker 容器监控；桌面发布前补桌面端 72h 稳定性/内存/FD 记录。
8. **少数 Phase 5 菜单项**：托盘右键菜单已补“立即刷新 / 打开看板 / 面板开关 / 退出”，不含调度详情只读项。

## 5. 结论

Phase 5 的核心桌面壳、统一本地服务端接入、React/Tauri bridge、托盘面板、窗口状态、单实例、登录窗口、续期 provider、自启动、数据迁移与打包链路已完成并通过编译/单测/真实会话冒烟；**尚未达到对外发布验收（签名公证、真实官网续期复验、告警通知、72h soak、降级演练）**。
