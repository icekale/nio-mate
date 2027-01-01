## Install

**macOS (14 or later)**: download `NIO-Mate-{version}-arm64.dmg` for Apple silicon or `NIO-Mate-{version}-intel.dmg` for Intel, and drag the app to Applications.

> The app has no Apple developer signature and is not notarized, so macOS blocks it the first time. Double-click it once, close the message, then open System Settings → Privacy & Security and click Open Anyway. If there is no such button, run `xattr -dr com.apple.quarantine "/Applications/NIO Mate.app"` in Terminal.

**Docker (x86_64 and arm64)**:

```bash
docker pull ghcr.io/icekale/nio-mate:{version}
```

Docker Hub has the same image: `docker pull icekale/nio-mate:{version}`. If neither works, download `nio-mate-{version}-docker-*.tar.gz` for your architecture and import it with `docker load -i <file>`. See the [README](https://github.com/icekale/nio-mate/blob/v{version}/README.en.md#docker) for how to start it, and the [deployment guide](https://github.com/icekale/nio-mate/blob/v{version}/deploy/unraid/README.en.md) for Unraid. Notifications are in Chinese unless you set `NIO_LANG=en`.

**Android (10 or later, 64-bit)**: set up the Docker version first, then download `NIO-Mate-{version}-android.apk` on the phone and install it. Uninstall a version you built yourself first.

## What's new
