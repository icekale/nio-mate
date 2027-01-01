# Moving to Unraid (Docker session version)

[中文](README.md)

Goal: run `nio-mate:session` on Unraid and move the sign-in and earlier data from Docker on your own computer along with it, without signing in again.

## 0. Requirements

- Unraid 6.10 or later, x86_64.
- The access password can be created when you first open the dashboard, or set beforehand with `NIO_WEB_PASSWORD`. If the data you move already contains records, it can't be created from another device, and you have to use `NIO_WEB_PASSWORD`. In v2.9.1 and earlier it must be set.

## 1. Stop the local container and export data and keys

```bash
# On the Mac
docker compose -f apps/session/compose.yaml stop session
mkdir -p ~/nio-mate-migrate
docker run --rm -v nio-mate-session_session-data:/from:ro -v "$HOME/nio-mate-migrate":/to alpine \
  tar -czf /to/session-data.tar.gz -C /from .
docker run --rm -v nio-mate-session_session-keys:/from:ro -v "$HOME/nio-mate-migrate":/to alpine \
  tar -czf /to/session-keys.tar.gz -C /from .
scp ~/nio-mate-migrate/session-*.tar.gz root@UNRAID_IP:/mnt/user/appdata/nio-mate/
```

The two archives are the encrypted session (`session.enc`, earlier data, `settings.env`) and the session key (`session.key`). They must be restored as a pair.

## 2. Prepare folders, code and data on Unraid

```bash
# Unraid terminal
mkdir -p /mnt/user/appdata/nio-mate/{data,keys,src}
cd /mnt/user/appdata/nio-mate
tar -xzf session-data.tar.gz -C data
tar -xzf session-keys.tar.gz -C keys
rm -f session-data.tar.gz session-keys.tar.gz
chown -R 10001:10001 data keys

cd src
curl -L https://github.com/icekale/nio-mate/archive/refs/heads/main.tar.gz | tar -xz --strip-components=1
```

## 3. Prepare the image

Download the published image and give it the name used in the steps below:

```bash
docker pull ghcr.io/icekale/nio-mate:latest
docker tag ghcr.io/icekale/nio-mate:latest nio-mate:session
```

You can also build it yourself on Unraid:

```bash
cd /mnt/user/appdata/nio-mate/src
docker build -f apps/session/Dockerfile.rust -t nio-mate:session .
```

## 4. Start it

Method A: Compose (requires the Compose Manager plugin or `docker compose`)

```bash
cd /mnt/user/appdata/nio-mate/src
NIO_WEB_PASSWORD='your access password' \
  docker compose -f deploy/unraid/compose.yaml up -d
```

Method B: the Docker page of Unraid

1. Copy `deploy/unraid/nio-mate.xml` to `/boot/config/plugins/dockerMan/templates-user/`.
2. Docker → Add Container → choose the template `nio-mate` → enter the access password → Apply.

Method C: directly in the terminal

```bash
docker run -d --name nio-mate --init --restart unless-stopped \
  --read-only --tmpfs /tmp:rw,nosuid,nodev,mode=1777,size=64m \
  --cap-drop=ALL \
  --security-opt no-new-privileges:true \
  --health-cmd "wget -q -O /dev/null http://127.0.0.1:17861/health" --health-interval 1m --health-timeout 3s --health-start-period 5s \
  -p 17861:17861 \
  -e NIO_WEB_PASSWORD='your access password' \
  -v /mnt/user/appdata/nio-mate/data:/data \
  -v /mnt/user/appdata/nio-mate/keys:/keys \
  nio-mate:session
```

## 5. Check

```bash
docker inspect -f '{{.State.Health.Status}}' nio-mate   # should be healthy about 1 minute after starting
```

- Open `http://UNRAID_IP:17861/` in a browser and enter the access password. You should be signed in right away and see your cars.
- Points and task centre data in the "Automatic tasks" panel should be normal. The switches for automatic tasks move along with `profiles/<account>/account.env`.
- If the sign-in has expired, the page asks you to sign in again with your phone number and an SMS code or password.

Once everything works on Unraid, just leave the local container stopped. To go back, run `docker compose -f apps/session/compose.yaml start session`.

## Remote access: Cloudflare Tunnel

First read [Remote access](../../README.en.md#remote-access) in the main README, create the tunnel in the Cloudflare dashboard and get the token. Then run this in the Unraid terminal:

```bash
docker run -d --name cloudflared --restart unless-stopped \
  --read-only --cap-drop=ALL --security-opt no-new-privileges:true \
  -e TUNNEL_TOKEN='your token' \
  cloudflare/cloudflared:latest tunnel --no-autoupdate run
docker logs cloudflared 2>&1 | grep Registered   # any output means it is connected
```

Enter `http://UNRAID_IP:17861` as the Service URL in the Cloudflare dashboard. Don't enter `localhost`, which is the cloudflared container itself.

When you no longer need it, run `docker rm -f cloudflared`. The public address stops working immediately, and NIO Mate is not affected. If it can't connect, first check that your network allows outgoing connections to port 7844 (TCP and UDP).

## Updating

If you installed it on the Docker page, click the nio-mate icon and choose Force Update. If you started it with Compose:

```bash
docker pull ghcr.io/icekale/nio-mate:latest
docker tag ghcr.io/icekale/nio-mate:latest nio-mate:session
cd /mnt/user/appdata/nio-mate/src
NIO_WEB_PASSWORD='your access password' docker compose -f deploy/unraid/compose.yaml up -d
```

## Upgrading from the old image

The old and new versions use the same image name, port, and `data` and `keys` folders, so your sign-in and earlier data are kept. Make a backup before upgrading, then update the code and image:

```bash
cd /mnt/user/appdata/nio-mate
docker stop nio-mate
tar -czf "backup-$(date +%Y%m%d).tar.gz" data keys
docker tag nio-mate:session nio-mate:node-backup
curl -L https://github.com/icekale/nio-mate/archive/refs/heads/main.tar.gz | tar -xz --strip-components=1 -C src
```

Then repeat steps 3 and 4. If you started it on the Docker page or with `docker run`, run `docker rm nio-mate` first. The new version no longer uses a browser, so `--shm-size`, `--cap-add=SYS_CHROOT`, the seccomp option and `chromium-seccomp.json` can all be removed. On first start, the old shared vehicle status files are sorted into the folder of each car, and the original files are moved to `data/data/shared-vehicle-backup/`.

To go back, remove the new container, restore the backup of `data` and `keys`, and start with the image `nio-mate:node-backup`.

## Common problems

- **The page says that no account has been created yet**: there are records already, or you opened it through a public address or domain. Set `NIO_WEB_PASSWORD` and create the container again. It is then your password.
- **Forgotten password**: change `NIO_WEB_PASSWORD` to a new value and create the container again.
- **Opening mystery boxes automatically fails**: first check that the container can reach `palm.nio.com`. The reason for the failure is shown in the panel or log. The Docker version creates a fingerprint automatically from a local device profile, and you can temporarily override it with `NIO_MYSTERY_BOX_BLACKBOX`.
- **You are asked to sign in again**: the key and `session.enc` were not restored as a pair, or the session has expired. Just sign in again. Earlier data is not affected.
- **Permissions of the data folder**: the container runs as uid 10001, so `data` and `keys` need `chown -R 10001:10001`.
