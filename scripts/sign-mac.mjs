import { execFileSync } from "node:child_process";

const IDENTIFIER = "local.niodash.plus";
// 本地 ad-hoc 签名默认以二进制 cdhash 作为 designated requirement，
// 每次重新打包都会被 macOS 视为“新应用”，钥匙串授权无法沿用。
// 先用 --deep 完成嵌套组件签名，再单独为主 bundle 写入稳定的 identifier 要求。
const STABLE_REQUIREMENT = `=designated => identifier "${IDENTIFIER}"`;

export default async function sign(options) {
  if (options.identity) {
    const { signAsync } = await import("@electron/osx-sign");
    return signAsync(options);
  }
  const app = options.app;
  execFileSync("/usr/bin/codesign", [
    "--force", "--deep", "--sign", "-", "--timestamp=none", app,
  ], { stdio: "inherit" });
  execFileSync("/usr/bin/codesign", [
    "--force", "--sign", "-", "--timestamp=none",
    "--identifier", IDENTIFIER,
    "--requirements", STABLE_REQUIREMENT,
    app,
  ], { stdio: "inherit" });
  execFileSync("/usr/bin/codesign", ["--verify", "--deep", "--strict", app], { stdio: "inherit" });
}
