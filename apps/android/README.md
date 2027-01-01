# NIO Mate 安卓应用

Docker 版的客户端，设计见 [ADR 0026](../../docs/adr/0026-android-client.md)，内置的 Tailscale 见 [ADR 0029](../../docs/adr/0029-android-tailscale.md)，外网地址见 [ADR 0030](../../docs/adr/0030-cloudflare-tunnel.md)。需要 JDK 21、Go、Android SDK 36 和 NDK 28.2，支持安卓 10 及以上的 64 位手机。

```bash
(cd tailnet && go test .)
./gradlew testDebugUnitTest lintRelease assembleRelease
adb install -r build/outputs/apk/release/nio-mate-android-release.apk
```

这样构建的安装包用本机的调试密钥签名，只供自己安装，不能和 Releases 里的互相升级，换装要先卸载。版本号取自仓库根目录的 `package.json`。

## 发布

发布的安装包用一把长期密钥签名。安卓只允许同一把密钥签名的新版覆盖旧版，密钥丢了，已经装了的人只能卸载重装。

密钥不在仓库里，也没有交给 GitHub，只在维护者的电脑上（`~/.nio-mate-signing`），另有一份离线备份。在有密钥的电脑上，从标签的干净代码运行：

```bash
node scripts/bundle-android.mjs
```

生成 `release/NIO-Mate-版本号-android.apk`。脚本会核对证书指纹、包名和版本号，不对就停下。放在别处的密钥用 `NIO_ANDROID_SIGNING` 指定 `android.properties` 的路径。

推送标签后，`release.yml` 只建一个草稿版本。把安卓安装包加进去再公开：

```bash
version=$(node -p 'require("./package.json").version')
cd release
gh release download "v$version" -p SHA256SUMS.txt --clobber
shasum -a 256 "NIO-Mate-$version-android.apk" >> SHA256SUMS.txt
gh release upload "v$version" "NIO-Mate-$version-android.apk" SHA256SUMS.txt --clobber
gh release edit "v$version" --draft=false --latest
```

公开后在 Actions 里运行「发布主页」，主页上的安装包才会换成这一版，见 [ADR 0060](../../docs/adr/0060-update-copies.md)。
