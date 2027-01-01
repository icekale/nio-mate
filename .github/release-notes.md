## 安装

**macOS（14 及以上）**：Apple 芯片下载 `NIO-Mate-{version}-arm64.dmg`，Intel 下载 `NIO-Mate-{version}-intel.dmg`，把应用拖到「应用程序」。

> 应用没有 Apple 开发者签名，也没有经过公证，第一次打开会被系统拦截。先双击打开一次并关闭提示，再到「系统设置 → 隐私与安全性」点「仍要打开」。没有这个按钮时，在终端运行 `xattr -dr com.apple.quarantine "/Applications/NIO Mate.app"`。

**Docker（x86_64 和 arm64）**：

```bash
docker pull ghcr.io/icekale/nio-mate:{version}
```

Docker Hub 上是同一个镜像：`docker pull icekale/nio-mate:{version}`。都拉不动时，下载对应架构的 `nio-mate-{version}-docker-*.tar.gz`，用 `docker load -i 文件名` 导入。启动方法见 [README](https://github.com/icekale/nio-mate/blob/v{version}/README.md#docker-多车看板)，Unraid 见[部署说明](https://github.com/icekale/nio-mate/blob/v{version}/deploy/unraid/README.md)。

**安卓（10 及以上，64 位）**：先部署好 Docker 版，再用手机下载 `NIO-Mate-{version}-android.apk` 安装。自己构建过的要先卸载。

## 更新内容
