# ADR 0010：D1 Chromium sidecar 预算（打包 / RSS / 签名与公证）

> 决策：D1 回退分支（Chromium sidecar 打包体积 / RSS / 签名与公证预算） · 状态基线：`feat/tauri-poc @ 6929cbf` + Phase 2 POC 证据（round-4 更新，`generated_at_utc: 2026-12-25T00:28:07Z`；矩阵 PASS 13 / PENDING_USER 15 / FAIL 42 / BLOCKED 0；sidecar 证据仍为整改前重测，sidecar/ 未改动；raw acceptance 字段已标注为 S4 FAIL） · 日期：2026-12-24

## Status（状态）

**Proposed（草案，未裁决）**。预算闸门按当前书面阈值 **FAIL**；本 ADR 记录已测数据与结论，不决定最终是否采用 sidecar。最终路径取决于 D1 真实登录闸门（见 [ADR 0008](0008-d1-desktop-login.md)）以及下方预算口径 / 公证方案裁决；证据不足以对“采用 trimmed 方案 + Developer ID 公证”或“保留 Electron helper”做出最终选择。

## Context（背景）

- 迁移计划 §5 Phase 2 项 5 与 §7.3：并行验证 Chromium sidecar 回退（Node + Playwright + Chromium）的打包体积 / RSS、签名与公证布局、隐藏 headed / offscreen / `--headless=new` 续期与 Black-Box 服务端接受度，给出明确 PASS/FAIL 与预算；若登录 / 续期 / Black-Box 任一 FAIL，桌面采用 sidecar；若 sidecar 打包 / 签名预算也不通过，则重新评估保留 Electron 作为登录 helper。
- `notes/desktop-spec.md` §8 G5（S1–S6）定义验收：S1 打包布局与体积预算（Node + `playwright-core` + Chromium `.app`、嵌套 helpers、`externalBin` 单可执行限制；从捆绑资源运行且不依赖系统 Node / Chromium）；S2 RSS 与生命周期（idle / active RSS、spawn / cancel / hard timeout / 父进程退出清理、环境清理、0600 Unix socket 或长度前缀 stdio、cookie 不落盘 / argv / env）；S3 签名 / 公证布局（嵌套 helpers 单独签名、hardened runtime、`codesign --verify --deep --strict`、公证 / stapling、稳定 designated requirement 或 Developer ID 计划）；S4 隐藏 / offscreen / `--headless=new` 续期与 Black-Box 服务端接受度；S5 `BrowserLoginProvider` 契约；S6 ADR 记录 PASS/FAIL 输入与选定路径。
- 测量环境：macOS 27.0（26A428），arm64（Apple M2，8 CPU，16 GiB RAM），Node v22.24.0，npm 10.9.9；无 Developer ID Application 证书，**公证未测**。脚本：`poc/tauri-poc/sidecar/`（`measure.sh`、`launch-test.mjs`、`resign.sh`、`check-plain-node.mjs`、`collect.py`、`test-page.html`）；证据：`evidence/sidecar-budget.json`（首测）与 `evidence/verification/sidecar-budget-rerun.json`（重测，`POC_SIDECAR_EVIDENCE`，exit 0）；说明：`notes/sidecar-budget.md`。两份 JSON 的 `acceptance` / `budget.overall.realNioAcceptance` 字段已由测量脚本的 `PENDING_USER` 标注为 **FAIL (S4)**（`acceptance_annotation` 保留原始脚本值与说明；原始测量值未改动），与矩阵一致。
- 重测与首测的 payload / zip 大小、bundle 大小、codesign 结果与逐模式 pass/fail 一致；RSS 变化约 1%。

## Decision（决策）

### 1. 预算闸门结论：按当前书面阈值 FAIL

提议阈值与实测对照（十进制 MB = 1,000,000 bytes；RSS 为 `ps -o rss=` 进程树求和含 Node；首测与重测数值见备注）：

| 指标 | 提议阈值 | 实测 | 结论 |
|---|---:|---|---|
| 未压缩 payload — 默认 `playwright-core install chromium`（官方 Node + `playwright-core` + Chromium + headless shell + ffmpeg） | ≤ 600 MB | **684.11 MB**（652.41 MiB） | **FAIL** |
| 未压缩 payload — trimmed Chromium-only（官方 Node + `playwright-core` + Chromium + ffmpeg，无 headless shell） | ≤ 600 MB | **484.49 MB**（462.05 MiB） | **PASS（有条件）** |
| 未压缩 payload — headless-shell-only（参考） | ≤ 600 MB | 327.82 MB（312.63 MiB） | PASS，但不能显示可见登录窗口 |
| 未压缩 payload — Homebrew 动态 Node closure + full default | ≤ 600 MB | 627.39 MB（598.33 MiB） | FAIL（MB）/ PASS（MiB）；且 Homebrew Node 需重定位，不适合直接打包 |
| 压缩 zip — full default | ≤ 250 MB | **297.19 MB**（283.43 MiB） | **FAIL** |
| 压缩 zip — trimmed Chromium-only | ≤ 250 MB | **206.63 MB**（197.06 MiB） | **PASS（有条件）** |
| 上游下载归档（Chrome for Testing + headless shell + ffmpeg + Node tarball） | ≤ 250 MB | 325.39 MB（310.32 MiB） | FAIL |
| Idle RSS — full Chromium sidecar 总计（offscreen-headed，Node + 浏览器树） | ≤ 300 MB | **903.87 MB**（重测；首测 900.87 MB；浏览器树 770.79 MB；其他 full 模式 906.79–915.03 MB） | **FAIL（约 3×）** |
| Idle RSS — headless-shell sidecar 总计 | ≤ 300 MB | **389.55 MB**（首测；重测 390.07 MB；浏览器树 256.44 MB PASS） | **FAIL**（总计），且不能显示可见登录窗口 |
| 加载 RSS — full Chromium sidecar 总计 | ≤ 450 MB | **959.3 MB**（offscreen-headed 重测；首测 958.86 MB；其他模式 941.87–972.96 MB） | **FAIL** |
| 加载 RSS — headless-shell sidecar 总计 | ≤ 450 MB | 436.0 MB（首测；重测 436.32 MB） | PASS（但不能显示可见登录窗口） |
| 物理 footprint（`footprint -p`，参考） | — | full Chromium idle 305–321 MiB（空页；重测 offscreen 308.0 MiB，launch 后约 212 MiB）；loaded 329.4–342.1 MiB | 仅参考；RSS 求和重复计入共享 framework 页（约 228 MB framework 被每个进程映射） |
| 启动时间（`chromium.launch()` resolve） | ≤ 5,000 ms | 热启动 245.6–700.9 ms（首测 257–826 ms）；冷启动 resigned-headless-full 2,893.1 ms（首测 2,046–2,377 ms） | **PASS** |
| 页面就绪（`goto` → JS/canvas） | ≤ 2,000 ms | 73.8–171.3 ms（重测；首测 83–165 ms） | **PASS** |
| Ad-hoc 嵌套优先 `codesign` + `codesign --verify --deep --strict` | 必须通过 | 13 项（4 dylibs、3 loose helpers、4 helper apps、framework、main app）签名，verify rc 0 | **PASS**；`spctl` rc 3 拒绝（ad-hoc 预期） |
| Ad-hoc + hardened runtime（`--options runtime`）启动 | 必须启动 | verify rc 0，**启动失败**（library validation：`mapping process and mapped file (non-platform) have different Team IDs`） | **FAIL** |
| 稳定 designated requirement（`=designated => identifier "local.niomate.app"`） | 本地稳定身份 | verify rc 0；`spctl` rc 3 | 本地 PASS；分发需 Developer ID + 公证 |
| 公证 / Gatekeeper 分发验收 | 发布必需 | **未测**（本机无 Developer ID Application 证书；`notarytool` 未运行） | **UNKNOWN** |
| 纯 Node 复用 `scripts/nio-login.ts` / `scripts/mystery-box-blackbox.ts`（tsx） | 必须可导入 | 两者导入并运行，检查通过；本地页面 Playwright Black-Box 返回 26 字符（重测 2,296 ms；首测 1,428 ms；**非服务端接受**） | **PASS（tsx）** |
| 纯 Node 复用（Node 22.24 原生 type-stripping） | — | 两者失败（`ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX`、`ERR_MODULE_NOT_FOUND`） | **FAIL** |
| 纯 Node 复用 `electron/nio-account.ts` | — | 静态 `import "electron"`（line 3）；无法导入 | **FAIL** |
| 真实 NIO 登录 / 续期 / 同盾 Black-Box 服务端接受度 | 实时闸门 | 无法执行：sidecar 无 `BrowserLoginProvider`（S5 FAIL）；矩阵 **S4 = FAIL** | **FAIL（未测；被 S5 与预算/公证阻塞）** |

**总体预算闸门：FAIL as written。** 体积预算只有在省略 199.61 MB `chromium-headless-shell` 并强制 full Chrome `executablePath`（含 `mystery-box-blackbox.ts` 通过 `NIO_CHROMIUM_PATH`）时才通过；默认 Playwright 安装两种体积预算均失败。300 MB idle RSS 阈值在 `ps -o rss=` 求和口径下对 full-Chromium 与 headless-shell 均失败；物理 footprint 明显更低（空页 305–321 MiB，创建页面前约 212 MiB，加载 329–342 MiB），但仍略高于 300 MiB 一旦有页面存在，指标与阈值需要显式裁决。

### 2. 建议（待裁决，不构成最终选择）

1. **预算口径与阈值必须显式裁决**：若保留 300 MB idle RSS 且采用 `ps -o rss=` 求和，则 full Chromium sidecar 不通过（约 3×），sidecar 只能作为已否决或需改阈值；若采用物理 footprint（`footprint -p`），full Chromium 空页约 305–321 MiB、加载约 329–342 MiB，需将阈值调整为 ≥ 350 MiB（loaded）或明确接受略超 300 MiB，并记录指标定义与采样方法。
2. **若走 sidecar 分支且保留 600/250 MB 体积阈值**：必须采用 **trimmed Chromium-only** 载荷（484.49 MB / 206.63 MB）：安装时省略 headless shell（`--no-shell` 或删除目录）、所有启动路径强制 full Chrome `executablePath`、`NIO_CHROMIUM_PATH` 指向捆绑 executable、sidecar TS 代码用 esbuild/tsx 预打包（当前 payload 未计入 sidecar JS bundle，预计 <1 MB）；并补做从捆绑资源运行、无系统 Node / Chromium 的端到端验证（S1）。
3. **签名 / 公证**：ad-hoc 仅适合本地 / 自建使用（`spctl` 拒绝，hardened runtime 启动失败）。对外分发必须取得 Apple Developer Program 与 Developer ID Application 证书（Team ID），对 Chromium 全部嵌套代码（4 dylibs、3 loose helpers、4 helper `.app`、framework、main `.app`）、Node 二进制及任何其他 sidecar 可执行文件以同一 Team ID inside-out 签名，启用 `--options runtime` 与安全时间戳，经 `xcrun notarytool submit --wait` 提交并 `xcrun stapler staple`，在干净机器上通过 `spctl --assess --type execute`；Tauri `externalBin` 仅支持单可执行文件，`Chromium.app` + helpers + framework 必须作为 Tauri resources 打包并在应用 bundle 内签名 / 公证。现有 `scripts/sign-mac.mjs`（`--deep` + ad-hoc 稳定 requirement）不足以用于公证。
4. **Sidecar 代码缺口**：`BrowserLoginProvider` 契约与成功 / 取消 / 超时 / 错误测试、独立 `parseWebLogin`、IPC-only cookie 传输（S5）未实现；`electron/nio-account.ts` 的 `visitSite` / `seedSiteCookie` / IPC 必须用 Playwright（context / cookies / `addCookies` / storageState）重建；`apps/session/browser.ts` 硬编码 `/usr/bin/chromium`、Xvfb/x11vnc、`process.send`，macOS sidecar 需原生 headed / offscreen 窗口与长度前缀 stdio 或 0600 Unix socket；`scripts/mystery-box-blackbox.ts` 在 `NIO_CHROMIUM_PATH` 未设时回退系统 Chrome `channel:"chrome"`，必须强制捆绑路径；Node 22.24 原生 type-stripping 不可用，需预打包。
5. **隐藏续期与 Black-Box 语义**：offscreen headed 暴露正常 `Chrome/148.0.0.0` UA，但 `--window-position=-3000,-3000` 未验证在 Dock / Mission Control / Cmd+Tab 不可见或永不聚焦；headless shell / full headless / `--headless=new` 暴露 `HeadlessChrome` UA（可能被检测）；本地页面同盾探针返回 26 字符值**不是服务端接受**。需真实站点验收（S4）。
6. **若预算 / 公证不可接受**：按迁移计划保留 Electron 作为登录 helper 一个发布周期，或重新评估分发方式；不得为“纯 Tauri”牺牲登录可靠性。

### 3. 确切缺失测量（做出最终预算 / 路径决定前必须补齐）

1. **公证 / Gatekeeper 实测**：使用 Developer ID Application 证书对 Node + Chromium 全部嵌套项 + sidecar 主应用做 hardened runtime 签名、`notarytool` 提交、stapling，并在干净机器上 `spctl` 验收（当前 UNKNOWN，无证书）。
2. **从捆绑资源运行（S1）**：把 trimmed payload 放入 Tauri 资源目录 / `.app` 内，在无系统 Node / Chromium 的环境启动 sidecar 并完成登录 / 续期测试；确认 `externalBin` 限制下的资源布局与加载路径。
3. **Trimmed 载荷端到端**：`playwright-core install chromium --no-shell`（或删除 headless shell 目录）后完整运行所有 launch 模式与 provider，确认无 headless shell 时 `executablePath` / `NIO_CHROMIUM_PATH` 路径正确；评估是否可进一步裁剪 Widevine `libwidevinecdm.dylib`（20.18 MB，登录可能不需要，未测）与无用资源。
4. **真实站点下的 RSS / footprint**：当前 loaded RSS / footprint 仅测本地测试页；需在真实 `https://www.nio.cn/` 登录与续期场景测量 idle / loaded / peak RSS（`ps -o rss=` 与 `footprint -p` 双口径）与 30 s 隐藏续期期间的 RSS，并确定预算指标与阈值。
5. **隐藏 / offscreen 窗口语义（S4）**：验证 sidecar 隐藏续期窗口在 Dock / Mission Control / Cmd+Tab 不可见、不抢焦点、不产生可见闪烁；对比 `--headless=new` / offscreen headed / 真实隐藏窗口的 UA、WebGL、检测特征。
6. **真实 NIO 登录 / 续期 / Black-Box 服务端接受度（S4）**：需真实账号与已实现的 sidecar provider（S5）；验证同盾 Black-Box 在 sidecar Chromium 中被服务端接受、隐藏续期成功、验证码流程可用。原始 JSON 中测量脚本记录的 `PENDING_USER` 已标注为 S4 FAIL（`acceptance_annotation`），因为无 `BrowserLoginProvider` 时不可执行，PENDING_USER 仅用于用户可执行行。
7. **生命周期与安全测试（S2）**：spawn / cancel / 硬超时 / 父进程退出清理（当前仅 `orphanPidsAfterClose=[]` 验证正常 close）；`NIO_WEB_PASSWORD` 等环境清理；0600 Unix socket 或长度前缀 stdio 协议；cookie 仅经 IPC、不落盘 / argv / env。
8. **Sidecar 主应用与 provider（S5）**：`BrowserLoginProvider` 契约测试（success / cancel / timeout / error）、独立 `parseWebLogin`、无 `scripts/` 依赖、cookie 传输；预打包 JS 体积计入总预算。
9. **macOS 版本 / 硬件矩阵**：仅在 macOS 27.0 / Apple M2 测量；若目标用户包含 Intel 或旧 macOS，需补测体积（x64 另算）与 RSS。

## Consequences（影响）

- **当前结论**：sidecar 预算闸门 FAIL，不能作为“已可行回退”宣称；D1 若因 WKWebView 真实登录 FAIL 而转向 sidecar，仍需先解决预算口径 / 裁剪 / 公证 / provider 等缺口（S1、S2、S5、S6）。
- **体积**：若接受 trimmed 方案，安装包体积仍显著大于纯 Tauri 应用（约 484 MB 未压缩 / 207 MB 压缩），下载 / 更新成本高；默认安装（684 MB / 297 MB zip）超出预算，不可直接发布。
- **内存**：按 `ps -o rss=` 求和，full Chromium sidecar 空闲约 904 MB、加载约 959 MB，是提议 300 / 450 MB 阈值的 2–3 倍；物理 footprint 约 308 MiB 空闲 / 330 MiB 加载，仍超过 300 MiB。若保留 300 MB 阈值，sidecar 方案与阈值不兼容。
- **签名 / 分发**：ad-hoc 只能在本地运行（`spctl` 拒绝、hardened runtime 启动失败）；对外分发依赖 Developer ID 证书与完整公证流程，且 Tauri 打包需把 Chromium 作为资源而非 `externalBin`，增加构建与发布复杂度。
- **过渡选项**：保留 Electron 登录 helper 可避免 sidecar 体积 / 内存 / 公证负担，但保留 Electron 运行时，与“桌面壳切换为 Tauri”的长期目标冲突，需在 Phase 5/6 重新收敛。
- 本 ADR 转为 Accepted 时，须同步更新 `docs/contracts/README.md` 决策表、迁移计划 §13、`poc/tauri-poc/REPORT.md`、`evidence/results.json`（S1/S2/S3/S4/S5/S6 与 D1）及 `notes/sidecar-budget.md` 的阈值口径。

## Related（关联）

- [ADR 0008：D1 桌面登录架构](0008-d1-desktop-login.md)
- [ADR 0009：D2 桌面前端 origin](0009-d2-desktop-origin.md)
- [sidecar-budget.md](../../poc/tauri-poc/notes/sidecar-budget.md)（完整测量方法、原始数字、签名 / 公证要求、风险）
- [desktop-spec.md](../../poc/tauri-poc/notes/desktop-spec.md)（§8 G5 S1–S6）
- [REPORT.md](../../poc/tauri-poc/REPORT.md)（§5 sidecar 预算数字 vs 阈值、§7 风险）
- [results.json](../../poc/tauri-poc/evidence/results.json)、`evidence/sidecar-budget.json`、`evidence/verification/sidecar-budget-rerun.json`
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§5 Phase 2 项 5、§7.3 登录与 Cookie 闸门、§7.5 打包签名更新、§13 D1）
