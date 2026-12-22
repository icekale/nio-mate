import { execFileSync } from "node:child_process";

// 未配置 Apple 证书的本地构建也需要有效的 ad hoc 签名才能在 Apple Silicon 启动。
export default async function sign(options) {
  if (options.identity) {
    const { signAsync } = await import("@electron/osx-sign");
    return signAsync(options);
  }
  execFileSync("/usr/bin/codesign", ["--force", "--deep", "--sign", "-", "--timestamp=none", options.app], { stdio: "inherit" });
  execFileSync("/usr/bin/codesign", ["--verify", "--deep", "--strict", options.app], { stdio: "inherit" });
}
