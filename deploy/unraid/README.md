# 迁移到 Unraid（Docker 会话版）

目标：在 Unraid 上运行 `nio-dash-plus:session`，并把本机 Docker 里的会话凭据和历史数据一起搬过去，不用重新登录。

## 0. 前提

- Unraid 6.10 及以上，x86_64。
- 本机镜像是 arm64，Unraid 是 x86_64，所以镜像要在 Unraid 上构建（或用 `buildx --platform linux/amd64`）。
- 访问密码是必须的：没有 `NIO_WEB_PASSWORD` 时，服务端只接受 `localhost` 的 Host。

## 1. 停掉本机容器，导出数据和凭据

```bash
# Mac 上
docker compose -f apps/session/compose.yaml stop session
mkdir -p ~/nio-dash-migrate
docker run --rm -v nio-dash-check_session-data:/from:ro -v "$HOME/nio-dash-migrate":/to alpine \
  tar -czf /to/session-data.tar.gz -C /from .
docker run --rm -v nio-dash-check_session-keys:/from:ro -v "$HOME/nio-dash-migrate":/to alpine \
  tar -czf /to/session-keys.tar.gz -C /from .
scp ~/nio-dash-migrate/session-*.tar.gz root@UNRAID_IP:/mnt/user/appdata/nio-dash-plus/
```

两个包分别是加密会话（`session.enc`、历史数据、`profiles/<账号>/config.env`）和会话密钥（`session.key`），必须成对恢复。

## 2. Unraid 上准备目录、代码和数据

```bash
# Unraid 终端
mkdir -p /mnt/user/appdata/nio-dash-plus/{data,keys,src}
cd /mnt/user/appdata/nio-dash-plus
tar -xzf session-data.tar.gz -C data
tar -xzf session-keys.tar.gz -C keys
rm -f session-data.tar.gz session-keys.tar.gz
chown -R 10001:10001 data keys

cd src
curl -L https://github.com/icekale/NIO-Dash-Plus/archive/refs/heads/v2/docker-session.tar.gz | tar -xz --strip-components=1
cp apps/session/chromium-seccomp.json /mnt/user/appdata/nio-dash-plus/chromium-seccomp.json
```

## 3. 构建镜像

```bash
cd /mnt/user/appdata/nio-dash-plus/src
docker build -f apps/session/Dockerfile -t nio-dash-plus:session .
```

## 4. 启动

方式 A：Compose（需要 Compose Manager 插件或 `docker compose`）

```bash
cd /mnt/user/appdata/nio-dash-plus/src
NIO_WEB_PASSWORD='你的访问密码' \
  docker compose -f deploy/unraid/compose.yaml up -d --build
```

方式 B：Unraid 的 Docker 页面

1. 把 `deploy/unraid/nio-dash-plus.xml` 复制到 `/boot/config/plugins/dockerMan/templates-user/`。
2. Docker → Add Container → 模板选 `nio-dash-plus` → 填访问密码 → Apply。

方式 C：终端直接运行

```bash
docker run -d --name nio-dash-plus --init --restart unless-stopped \
  --read-only --tmpfs /tmp:rw,nosuid,nodev,mode=1777,size=384m --shm-size=256m \
  --cap-drop=ALL --cap-add=SYS_CHROOT \
  --security-opt no-new-privileges:true \
  --security-opt seccomp=/mnt/user/appdata/nio-dash-plus/chromium-seccomp.json \
  --health-cmd "wget -q -O /dev/null http://127.0.0.1:17861/health" --health-interval 1m --health-timeout 3s --health-start-period 5s \
  -p 17861:17861 \
  -e NIO_WEB_PASSWORD='你的访问密码' \
  -v /mnt/user/appdata/nio-dash-plus/data:/data \
  -v /mnt/user/appdata/nio-dash-plus/keys:/keys \
  nio-dash-plus:session
```

## 5. 验证

```bash
docker logs nio-dash-plus          # 应出现「NIO-Dash Plus · 车辆看板已启动」
```

- 浏览器打开 `http://UNRAID_IP:17861/`，输入访问密码，应直接进入已登录状态并列出车辆。
- 「自动任务」面板里的积分、任务中心数据应正常；自动化开关随 `config.env` 一起迁移。
- 会话到期或被撤销时，页面会出现「登录蔚来账号」，在页面内完成短信或密码登录（限时 5 分钟）。

确认 Unraid 正常后，本机容器保持停止即可；需要回退时 `docker compose -f apps/session/compose.yaml start session`。

## 常见问题

- **页面 403**：没设 `NIO_WEB_PASSWORD`，或用了非 localhost 的地址访问。
- **登录组件打不开**：确认 seccomp 文件路径、`--cap-add=SYS_CHROOT`、`--shm-size=256m` 都在；`docker logs` 里会有 Chromium 的报错。
- **提示需要重新登录**：密钥和 `session.enc` 没成对恢复，或会话已过期；重新登录即可，历史数据不受影响。
- **数据目录权限**：容器以 uid 10001 运行，`data` 和 `keys` 必须 `chown -R 10001:10001`。
