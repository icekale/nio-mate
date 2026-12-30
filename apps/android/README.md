# NIO Mate 安卓应用

Docker 版的客户端，设计见 [ADR 0026](../../docs/adr/0026-android-client.md)，内置的 Tailscale 见 [ADR 0029](../../docs/adr/0029-android-tailscale.md)，外网地址见 [ADR 0030](../../docs/adr/0030-cloudflare-tunnel.md)。需要 JDK 21、Go、Android SDK 36 和 NDK 28.2，支持安卓 10 及以上的 64 位手机。

```bash
(cd tailnet && go test .)
./gradlew testDebugUnitTest lintRelease assembleRelease
adb install -r build/outputs/apk/release/nio-mate-android-release.apk
```

现在用本机的调试密钥签名，只供自己安装。版本号取自仓库根目录的 `package.json`。
