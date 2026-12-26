# ADR 0003：D7 legacy 部署收敛与退役

> 决策：D7（旧 `deploy/`：fetcher + nginx、QNAP 脚本） · 状态基线：`main @ 64537d9` + Phase 1 契约提交 · 日期：2026-12-24

## Status（状态）

Accepted（已裁决），Phase 1 出口生效；legacy 文件与约定的清理在 Phase 6 执行。

2026-12-26：已删除 `deploy/` 下的 fetcher、nginx、QNAP 与 `setup.sh` 文件。`scripts/fetch-all.ts --serve` 与旧 Node 会话服务随 TypeScript 核心一并删除，Vite 开发服务器改为转发到 `nio-mated`。`deploy/unraid/compose.yaml` 已切换到 Rust 镜像（`Dockerfile.rust`），CI 在 x86_64 上构建并启动该镜像。

## Context（背景）

- 当前 Docker 形态并存两种拓扑：
  - **基准 B——`apps/session` 单服务**：`apps/session/compose.yaml` 定义单个 `session` 服务（镜像 `nio-mate:session`，容器内 `17861`，宿主机固定发布 `127.0.0.1:17861`，卷 `session-data` / `session-keys`，只读根文件系统、`tmpfs /tmp:384m`、seccomp 文件、`NIO_WEB_PASSWORD`）。`deploy/unraid/compose.yaml` 已按同一单服务形态部署（`NIO_DASH_PORT:-17861`、宿主机 `data` / `keys` 目录）。
  - **legacy——`fetcher + nginx`**：`deploy/docker-compose.yml` 启动 `fetcher`（`deploy/Dockerfile.fetcher`）与 `web`（nginx，宿主端口 `${WEB_PORT:-8088}`）；`deploy/setup.sh`、`deploy/nginx.conf`、`deploy/qnap-setup.sh`、`deploy/qnap-cron-fetch.sh` 沿用 `nio-dashboard` / `nio-fetcher` 容器名。
- `scripts/fetch-all.ts --serve` 默认仅绑定 `127.0.0.1:8787`（`NIO_FETCH_HOST` / `NIO_FETCH_PORT`），需改为 `NIO_FETCH_HOST=0.0.0.0` 才能被 nginx 访问；fetcher 无鉴权、`deploy/nginx.conf` 只代理部分路由、`Dockerfile.fetcher` 缺少 `COPY src`，**不是等价基线**（[http-api.md](../contracts/http-api.md) §1、[files.md](../contracts/files.md) §1.1、迁移计划 §2.2）。
- 迁移计划 §3.3 要求 Phase 4 的 Docker 形态为 Rust `nio-mate serve` + 保留的登录浏览器 sidecar，继续使用 `/data`、`/keys` 与端口约定；D7 需在 Phase 1 出口前裁决（§13）。

## Decision（决策）

1. **统一拓扑**：Docker 部署收敛到 `apps/session` 单服务形态。Phase 4 起由同一镜像 / 同一服务提供：
   - Rust 主服务（`nio-mate serve`，监听 `17861`）接管 `apps/session/server.ts` 与 `scripts/app-server.ts` 职责；
   - 登录浏览器 worker（Node + Playwright + Chromium + Xvfb + x11vnc）作为同容器 sidecar 保留；
   - 保持卷 `session-data` / `session-keys`、容器路径 `/data` / `/keys`、宿主机发布方式、`NIO_WEB_PASSWORD`、只读 / seccomp / tmpfs 等约束；`apps/session/compose.yaml` 与 `deploy/unraid/compose.yaml` 作为部署入口随 Phase 4 更新，不改用户数据布局。
2. **legacy 标记退役**：`scripts/fetch-all.ts --serve` + nginx + QNAP 脚本自本 ADR 起弃用——
   - 不新增功能，不修复路由差异；
   - 不作为等价基线，不进入 OpenAPI、契约测试或影子比对；
   - 不在 HTTP API 兼容承诺内，仅可按需保留用于排障 / 过渡。
3. **Phase 6 清理**：迁移 / 删除 legacy 文件与约定，包括 `scripts/fetch-all.ts` 的 `--serve` 旧入口、`deploy/docker-compose.yml`、`deploy/Dockerfile.fetcher`、`deploy/nginx.conf`、`deploy/qnap-setup.sh`、`deploy/qnap-cron-fetch.sh`，以及 QNAP 的 `nio-dashboard` / `nio-fetcher` 命名约定；从 legacy 数据目录迁移到单服务卷（`/data`、`/keys`）的迁移说明 / 脚本与删除同在 Phase 6 收口决定。旧用户应先切换到 `apps/session` 单服务形态再升级到 Phase 4 镜像。
4. **CLI 过渡**：`scripts/fetch-all.ts` 的 `--watch` 与拉取 CLI 逻辑按迁移计划 §6 的 P1 迁入 `nio-mated` 或退役；不以 legacy `--serve` 形态继续演进。
5. 若未来需要重新把 legacy 形态作为受支持部署，必须新增 ADR。

## Consequences（影响）

- 文档、CI 与验收只以 `scripts/app-server.ts`（基准 A）与 `apps/session/server.ts`（基准 B）为准；legacy 路由差异不再投入修复。
- Phase 6 前 legacy 文件仍可能在仓库中，但状态为弃用；快照 / 回滚文档不将其列为恢复目标。
- Docker 迁移保留端口与卷约定，降低升级 / 回滚成本；Phase 4 仍保留 TS 服务作为回滚路径。
- 与 [ADR 0001](0001-d3-side-features.md) 一致：福利 / 库存 / 照片 / 快速更新等侧功能在单服务容器内由 Node sidecar 提供；legacy `fetch-all --serve` 不承担该职责。
- QNAP / Unraid 用户需要按 `apps/session` / `deploy/unraid` 单服务 compose 部署；QNAP 旧脚本不再维护。

## Related（关联）

- [http-api.md](../contracts/http-api.md)（§1 入口与基线、§6 路由族归属、§7 版本策略）
- [files.md](../contracts/files.md)（§1.1 运行形态）
- [ADR 0001：D3 侧功能去留](0001-d3-side-features.md)
- [rust-tauri-migration-plan.md](../rust-tauri-migration-plan.md)（§2.2、§3.3、§4.2、§6、§13 D7）
- `apps/session/compose.yaml`、`deploy/unraid/compose.yaml`
