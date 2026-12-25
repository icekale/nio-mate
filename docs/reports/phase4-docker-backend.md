# Phase 4 报告：Rust 接管 Docker 后端

> 状态：**代码侧主体完成，出口验证未全部关闭**
> 分支：`feat/rust-core`（Phase 4 批次 1–12）
> 日期：2026-12-25

## 1. 已交付批次

| 批次 | 提交 | 内容 |
|---|---|---|
| 1 | `4b76cda` | `nio-auth`：AES-256-GCM Electron / Docker 双 envelope、密钥矩阵、`parseWebLogin`、`profile` / `vehicleKey`、`dash_auth` / `dash_view` |
| 2 | `55a1b07` | `nio-auth`：`SessionMachine` 续期/退避状态机、Docker / Electron 生产会话存储 |
| 3 | `8633548` | `nio-fetch`：车辆 / widget URL、GET 签名、widget 签名、网关白名单、错误分类 |
| 4 | `e504559` | `nio-fetch`：受白名单约束的会话 HTTP 客户端（续期重试）、轮询间隔（行驶/白天/夜间/FOTA） |
| 5 | `2ac28e0` | `nio-api`：Docker 会话 HTTP 服务（`/health`、密码门、`dash_auth` / `dash_view`、会话写路由、静态与 `/data/*`、Host/Origin/CSRF 守卫） |
| 6 | `91d5de1` | `nio-api`：`StoreWorkspace` 接入 `nio-store`（行程、车辆状态、软件更新、补能会话/摘要/费用覆盖、围栏、车辆/全局设置、统计、签到历史） |
| 7 | `ad50092` | `nio-sidecar`：独立进程组、超时/取消整组回收、X display 锁清理 |
| 8 | `4bc38a1` | `nio-mated`：Rust 守护进程入口；`apps/session/Dockerfile.rust` + Compose 切换 |
| 9 | `c0692fd` | 车辆快照解析、GCJ-02→WGS-84、历史裁剪、`vehicle.json` / `history.json` / `last-fetch.json` 与 SQLite 落库 |
| 10 | `3dbd42d` | 登录/续期经 sidecar 执行（`bridge.ts` 行协议桥接）、会话加密保存 |
| 11 | `6035de0` | 车辆轮询（REST→widget 回退、续期联动、落库）、守护进程调度循环 |
| 12 | `566517d` | 配置读写与掩码、卡片布局、触发入口、拉取日志、逆地理编码 |

## 2. 验证

- `cargo fmt --all -- --check`：通过
- `cargo clippy --all-targets -- -D warnings`：通过
- `cargo test`：83 passed / 0 failed
- 关键覆盖：
  - session 固定向量、密钥矩阵、账户状态迁移
  - 签名 golden 向量、白名单、错误分类
  - 会话 HTTP 鉴权、Cookie、CSRF/Origin、静态与 `/data/*`
  - `StoreWorkspace` 核心路由端到端（SQLite 临时库）
  - sidecar 正常退出、超时、取消与后台子进程回收
  - 登录 sidecar 假进程 → 加密会话落盘
  - mock transport 续期重试 → 车辆快照/位置/历史落盘
  - 配置掩码与写回、布局、触发、拉取日志、地理编码参数校验

## 3. 尚未关闭的 Phase 4 出口项

以下项目在本次代码工作中**未完成或未验证**，不能视为 Phase 4 已完全收口：

1. **真实登录 / 续期 / 切换 / 2FA / reauth 集成测试**：需要真实账号与浏览器 sidecar 环境；当前只用假 sidecar 进程验证了协议与落盘。
2. **`/screen` WebSocket 原始 TCP splice**：尚未在 `nio-api` 中实现。
3. **D3 保留的 Node sidecar 路由同源代理**：`/api/welfare*`、`/api/stock-watch*`、`/api/vehicle-photos*`、`/api/quick-auth`、`/api/auth-slots` 尚未由 Rust 代理到 Node sidecar。
4. **备份 / 恢复** `/api/backup`、托盘 `/api/tray`、存储文件 `/api/storage-files` 尚未迁移。
5. **Docker 构建与升级 / 回滚演练**：`Dockerfile.rust` 已编写但未在本机执行镜像构建；旧数据升级与回滚未演练。
6. **72 小时稳定性与内存测试**、双跑 / 金丝雀流量切换开关未执行。
7. **`/screen`、多账号 / 多车升级隔离的 Docker 集成回归**未执行。

## 4. 切换与回滚建议

- 切换前备份 `/data`、`/keys` 与 SQLite 文件。
- 使用 `nio-store` 的 `scope-migrate` 先干跑再 `--apply`。
- Compose 中回退 `dockerfile: apps/session/Dockerfile` 可恢复原 Node 服务；`/data` 与 `/keys` 卷格式兼容。
- 新会话密文与密钥格式沿用冻结契约，不跨端转换。
