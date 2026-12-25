import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const appName = "NIO Mate";
const outDir = path.join(root, "release");
const appDir = path.join(outDir, `${appName}.app`);
const contents = path.join(appDir, "Contents");
const macos = path.join(contents, "MacOS");
const resources = path.join(contents, "Resources");
const appResources = path.join(resources, "app");
const version = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version;

const mainBin = path.join(root, "target", "release", "nio-mate-desktop");
const matedBin = path.join(root, "target", "release", "nio-mated");
if (!fs.existsSync(mainBin) || !fs.existsSync(matedBin)) {
  console.error("缺少 release 二进制：请先运行 cargo build --release -p nio-mated -p nio-mate-desktop");
  process.exit(1);
}

fs.rmSync(appDir, { recursive: true, force: true });
fs.mkdirSync(macos, { recursive: true });
fs.mkdirSync(path.join(resources, "bin"), { recursive: true });

fs.copyFileSync(mainBin, path.join(macos, appName));
fs.chmodSync(path.join(macos, appName), 0o755);
fs.copyFileSync(matedBin, path.join(resources, "bin", "nio-mated"));
fs.chmodSync(path.join(resources, "bin", "nio-mated"), 0o755);

// Stage the web assets and sidecar scripts built by scripts/build-tauri.mjs.
execFileSync(process.execPath, [path.join(root, "scripts", "build-tauri.mjs")], { stdio: "inherit" });
fs.cpSync(path.join(root, "src-tauri", "resources"), appResources, { recursive: true });
const icon = path.join(root, "src-tauri", "icons", "app.icns");
if (fs.existsSync(icon)) fs.copyFileSync(icon, path.join(resources, "app.icns"));

const plist = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>${appName}</string>
  <key>CFBundleDisplayName</key><string>${appName}</string>
  <key>CFBundleIdentifier</key><string>local.niomate.app</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleExecutable</key><string>${appName}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>app.icns</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
`;
fs.writeFileSync(path.join(contents, "Info.plist"), plist, "utf8");
fs.writeFileSync(path.join(resources, "PkgInfo"), "APPL????", "utf8");

const nodeBin = process.env.NIO_NODE_BIN?.trim();
if (nodeBin && fs.existsSync(nodeBin)) {
  fs.copyFileSync(nodeBin, path.join(resources, "bin", "node"));
  fs.chmodSync(path.join(resources, "bin", "node"), 0o755);
} else {
  console.warn("未设置 NIO_NODE_BIN：.app 不包含 Node 运行时，桌面启动时会从 PATH / NIO_NODE_BIN 查找 node");
}

// Ad-hoc sign the local build (no Developer ID / notarization available in this environment).
try {
  execFileSync("codesign", ["--force", "--deep", "--sign", "-", "--identifier", "local.niomate.app", appDir], { stdio: "inherit" });
  execFileSync("codesign", ["--verify", "--deep", "--strict", appDir], { stdio: "inherit" });
  console.log("codesign ad-hoc verify: OK");
} catch (err) {
  console.warn("codesign 未完成（本地 ad-hoc 可选）:", err instanceof Error ? err.message : err);
}

console.log("Bundled:", appDir);
