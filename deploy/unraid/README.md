# 迁移到 Unraid（Docker 会话版）

[English](README.en.md)

目标：在 Unraid 上运行 `nio-mate:session`，并把本机 Docker 里的会话凭据和历史数据一起搬过去，不用重新登录。

## 0. 前提

- Unraid 6.10 及以上，x86_64。
- 访问密码可以在第一次打开时创建，也可以用 `NIO_WEB_PASSWORD` 先设好。搬来的数据里已经有记录时，不能从其他设备创建，要用 `NIO_WEB_PASSWORD`。v2.9.1 及以前的版本必须设置它。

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

两个包分别是加密会话（`session.enc`、历史数据、`settings.env`）和会话密钥（`session.key`），必须成对恢复。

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
```

## 3. 准备镜像

下载发布的镜像，再改成下面步骤使用的名字：

```bash
docker pull ghcr.io/icekale/nio-mate:latest
docker tag ghcr.io/icekale/nio-mate:latest nio-mate:session
```

也可以在 Unraid 上自己构建：

```bash
cd /mnt/user/appdata/nio-mate/src
docker build -f apps/session/Dockerfile.rust -t nio-mate:session .
```

## 4. 启动

方式 A：Compose（需要 Compose Manager 插件或 `docker compose`）

```bash
cd /mnt/user/appdata/nio-mate/src
NIO_WEB_PASSWORD='你的访问密码' \
  docker compose -f deploy/unraid/compose.yaml up -d
```

方式 B：Unraid 的 Docker 页面

1. 把 `deploy/unraid/nio-mate.xml` 复制到 `/boot/config/plugins/dockerMan/templates-user/`。
2. Docker → Add Container → 模板选 `nio-mate` → 填访问密码 → Apply。

方式 C：终端直接运行

```bash
docker run -d --name nio-mate --init --restart unless-stopped \
  --read-only --tmpfs /tmp:rw,nosuid,nodev,mode=1777,size=64m \
  --cap-drop=ALL \
  --security-opt no-new-privileges:true \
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
- 「自动任务」面板里的积分、任务中心数据应正常；自动化开关随 `profiles/<账号>/account.env` 一起迁移。
- 登录失效时，页面会提示重新登录，用手机号和短信验证码或密码登录即可。

确认 Unraid 正常后，本机容器保持停止即可；需要回退时 `docker compose -f apps/session/compose.yaml start session`。

## 外网访问：Cloudflare Tunnel

先看主 README 的[外网访问](../../README.md#外网访问)，在 Cloudflare 后台建好隧道，拿到令牌。然后在 Unraid 终端运行：

```bash
docker run -d --name cloudflared --restart unless-stopped \
  --read-only --cap-drop=ALL --security-opt no-new-privileges:true \
  -e TUNNEL_TOKEN='你的令牌' \
  cloudflare/cloudflared:latest tunnel --no-autoupdate run
docker logs cloudflared 2>&1 | grep Registered   # 有输出就是连上了
```

后台的 Service URL 填 `http://UNRAID_IP:17861`，不要填 `localhost`，那是 cloudflared 容器自己。

不用时运行 `docker rm -f cloudflared`，外网地址立即失效，NIO Mate 不受影响。连不上时先确认网络允许访问外面的 7844 端口（TCP 和 UDP）。

## 更新到新版本

用 Docker 页面安装的，点 nio-mate 图标选「强制更新」。用 Compose 启动的：

```bash
docker pull ghcr.io/icekale/nio-mate:latest
docker tag ghcr.io/icekale/nio-mate:latest nio-mate:session
cd /mnt/user/appdata/nio-mate/src
NIO_WEB_PASSWORD='你的访问密码' docker compose -f deploy/unraid/compose.yaml up -d
```

## 从旧版镜像升级

旧版和新版使用相同的镜像名、端口、`data` 与 `keys` 目录，登录和历史数据会保留。升级前先备份，再更新代码和镜像：

```bash
cd /mnt/user/appdata/nio-mate
docker stop nio-mate
tar -czf "backup-$(date +%Y%m%d).tar.gz" data keys
docker tag nio-mate:session nio-mate:node-backup
curl -L https://github.com/icekale/nio-mate/archive/refs/heads/main.tar.gz | tar -xz --strip-components=1 -C src
```

然后重做第 3、4 步；用 Docker 页面或 `docker run` 启动的，先 `docker rm nio-mate`。新版不再使用浏览器，`--shm-size`、`--cap-add=SYS_CHROOT` 和 seccomp 参数以及 `chromium-seccomp.json` 都可以删掉。首次启动会把旧的共用车况文件归到各车目录，原文件移到 `data/data/shared-vehicle-backup/`。

需要回退时，删除新容器，恢复备份的 `data` 和 `keys`，再用 `nio-mate:node-backup` 镜像启动。

## 常见问题

- **页面显示「还没有创建账户」**：里面已经有记录，或是从外网地址、域名打开的。设置 `NIO_WEB_PASSWORD` 后重新创建容器，它就是你的密码。
- **忘记密码**：把 `NIO_WEB_PASSWORD` 换成一个新的值，重新创建容器。
- **自动开盲盒失败**：先确认容器能访问 `palm.nio.com`，失败原因会显示在面板/日志里；Docker 版会用本机设备画像自动生成指纹，也可临时填写 `NIO_MYSTERY_BOX_BLACKBOX` 覆盖。
- **提示需要重新登录**：密钥和 `session.enc` 没成对恢复，或会话已过期；重新登录即可，历史数据不受影响。
- **数据目录权限**：容器以 uid 10001 运行，`data` 和 `keys` 必须 `chown -R 10001:10001`。
