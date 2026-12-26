# 迁移到 Unraid（Docker 会话版）

目标：在 Unraid 上运行 `nio-mate:session`，并把本机 Docker 里的会话凭据和历史数据一起搬过去，不用重新登录。

## 0. 前提

- Unraid 6.10 及以上，x86_64。
- 本机镜像是 arm64，Unraid 是 x86_64，所以镜像要在 Unraid 上构建（或用 `buildx --platform linux/amd64`）。
- 访问密码是必须的：没有 `NIO_WEB_PASSWORD` 时，服务端只接受 `localhost` 的 Host。

## 1. 停掉本机容器，导出数据和凭据

```bash
# Mac 上
docker compose -f apps/session/compose.yaml stop session
mkdir -p ~/nio-mate-migrate
docker run --rm -v nio-mate-session_session-data:/from:ro -v "$HOME/nio-mate-migrate":/to alpine \
  tar -czf /to/session-data.tar.gz -C /from .
docker run --rm -v nio-mate-session_session-keys:/from:ro -v "$HOME/nio-mate-migrate":/to alpine \
  tar -czf /to/session-keys.tar.gz -C /from .
scp ~/nio-mate-migrate/session-*.tar.gz root@UNRAID_IP:/mnt/user/appdata/nio-mate/
```

两个包分别是加密会话（`session.enc`、历史数据、`profiles/<账号>/config.env`）和会话密钥（`session.key`），必须成对恢复。

## 2. Unraid 上准备目录、代码和数据

```bash
# Unraid 终端
mkdir -p /mnt/user/appdata/nio-mate/{data,keys,src}
cd /mnt/user/appdata/nio-mate
tar -xzf session-data.tar.gz -C data
tar -xzf session-keys.tar.gz -C keys
rm -f session-data.tar.gz session-keys.tar.gz
chown -R 10001:10001 data keys

cd src
curl -L https://github.com/icekale/nio-mate/archive/refs/heads/main.tar.gz | tar -xz --strip-components=1
cp apps/session/chromium-seccomp.json /mnt/user/appdata/nio-mate/chromium-seccomp.json
```

## 3. 构建镜像

```bash
cd /mnt/user/appdata/nio-mate/src
docker build -f apps/session/Dockerfile.rust -t nio-mate:session .
```

## 4. 启动

方式 A：Compose（需要 Compose Manager 插件或 `docker compose`）

```bash
cd /mnt/user/appdata/nio-mate/src
NIO_WEB_PASSWORD='你的访问密码' \
  docker compose -f deploy/unraid/compose.yaml up -d --build
```

方式 B：Unraid 的 Docker 页面

1. 把 `deploy/unraid/nio-mate.xml` 复制到 `/boot/config/plugins/dockerMan/templates-user/`。
2. Docker → Add Container → 模板选 `nio-mate` → 填访问密码 → Apply。

方式 C：终端直接运行

```bash
docker run -d --name nio-mate --init --restart unless-stopped \
  --read-only --tmpfs /tmp:rw,nosuid,nodev,mode=1777,size=384m --shm-size=256m \
  --cap-drop=ALL --cap-add=SYS_CHROOT \
  --security-opt no-new-privileges:true \
  --security-opt seccomp=/mnt/user/appdata/nio-mate/chromium-seccomp.json \
  --health-cmd "wget -q -O /dev/null http://127.0.0.1:17861/health" --health-interval 1m --health-timeout 3s --health-start-period 5s \
  -p 17861:17861 \
  -e NIO_WEB_PASSWORD='你的访问密码' \
  -v /mnt/user/appdata/nio-mate/data:/data \
  -v /mnt/user/appdata/nio-mate/keys:/keys \
  nio-mate:session
```

## 5. 验证

```bash
docker inspect -f '{{.State.Health.Status}}' nio-mate   # 启动约 1 分钟后应为 healthy
```

- 浏览器打开 `http://UNRAID_IP:17861/`，输入访问密码，应直接进入已登录状态并列出车辆。
- 「自动任务」面板里的积分、任务中心数据应正常；自动化开关随 `config.env` 一起迁移。
- 会话到期或被撤销时，页面会出现「登录蔚来账号」，在页面内完成短信或密码登录（限时 5 分钟）。

确认 Unraid 正常后，本机容器保持停止即可；需要回退时 `docker compose -f apps/session/compose.yaml start session`。

## 从旧版 Node 镜像升级

旧版和新版使用相同的镜像名、端口、`data` 与 `keys` 目录，登录和历史数据会保留。升级前先备份，再更新代码并重新构建：

```bash
cd /mnt/user/appdata/nio-mate
docker stop nio-mate
tar -czf "backup-$(date +%Y%m%d).tar.gz" data keys
docker tag nio-mate:session nio-mate:node-backup
curl -L https://github.com/icekale/nio-mate/archive/refs/heads/main.tar.gz | tar -xz --strip-components=1 -C src
```

然后重做第 3、4 步；用 Docker 页面或 `docker run` 启动的，先 `docker rm nio-mate`。首次启动会把旧的共用车况文件归到各车目录，原文件移到 `data/data/shared-vehicle-backup/`。

需要回退时，删除新容器，恢复备份的 `data` 和 `keys`，再用 `nio-mate:node-backup` 镜像启动。

## 常见问题

- **页面 403**：没设 `NIO_WEB_PASSWORD`，或用了非 localhost 的地址访问。
- **登录组件打不开**：确认 seccomp 文件路径、`--cap-add=SYS_CHROOT`、`--shm-size=256m` 都在；`docker logs` 里会有 Chromium 的报错。
- **提示需要重新登录**：密钥和 `session.enc` 没成对恢复，或会话已过期；重新登录即可，历史数据不受影响。
- **数据目录权限**：容器以 uid 10001 运行，`data` 和 `keys` 必须 `chown -R 10001:10001`。
