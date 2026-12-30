# NIO Mate 安卓应用

Docker 版的客户端，设计见 [ADR 0026](../../docs/adr/0026-android-client.md)。需要 JDK 21 和 Android SDK 36，支持安卓 10 及以上。

```bash
./gradlew testDebugUnitTest lintRelease assembleRelease
adb install -r build/outputs/apk/release/nio-mate-android-release.apk
```

现在用本机的调试密钥签名，只供自己安装。版本号取自仓库根目录的 `package.json`。
