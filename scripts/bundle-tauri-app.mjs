import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { addLanguages, addWidget } from "./mac-widget.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const appName = "NIO Mate";
// macOS knows widgets by this. Another one lets a test build be next to the installed app. It then
// keeps its data in the folder of that name, also when a click on its widget starts it.
const ownId = "local.niomate.app";
const appId = process.env.NIO_APP_ID || ownId;
const ownData = appId === ownId ? "" : `
  <key>LSEnvironment</key>
  <dict><key>NIO_DESKTOP_DATA_DIR</key><string>${path.join(os.homedir(), "Library", "Application Support", appId)}</string></dict>`;
const outDir = path.join(root, "release");
const appDir = path.join(outDir, `${appName}.app`);
const contents = path.join(appDir, "Contents");
const macos = path.join(contents, "MacOS");
const resources = path.join(contents, "Resources");
const appResources = path.join(resources, "app");
const version = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version;

const mainBin = path.join(root, "target", "release", "nio-mate-desktop");
if (!fs.existsSync(mainBin)) {
  console.error("缺少 release 二进制：请先运行 cargo build --release -p nio-mate-desktop");
  process.exit(1);
}

fs.rmSync(appDir, { recursive: true, force: true });
fs.mkdirSync(macos, { recursive: true });
fs.mkdirSync(resources, { recursive: true });

fs.copyFileSync(mainBin, path.join(macos, appName));
fs.chmodSync(path.join(macos, appName), 0o755);

// Stage the web assets built by scripts/build-tauri.mjs.
execFileSync(process.execPath, [path.join(root, "scripts", "build-tauri.mjs")], { stdio: "inherit" });
fs.cpSync(path.join(root, "src-tauri", "resources"), appResources, { recursive: true });
const icon = path.join(root, "src-tauri", "icons", "app.icns");
if (fs.existsSync(icon)) fs.copyFileSync(icon, path.join(resources, "app.icns"));

const localNetwork = "用来查找和连接家里的 NIO Mate 服务器。";
const plist = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
  <key>CFBundleName</key><string>${appName}</string>
  <key>CFBundleDisplayName</key><string>${appName}</string>
  <key>CFBundleIdentifier</key><string>${appId}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleExecutable</key><string>${appName}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>app.icns</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>${localNetwork}</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>CFBundleURLTypes</key>
  <array><dict>
    <key>CFBundleURLName</key><string>${appId}</string>
    <key>CFBundleURLSchemes</key><array><string>nio-mate</string></array>
  </dict></array>${ownData}
</dict>
</plist>
`;
fs.writeFileSync(path.join(contents, "Info.plist"), plist, "utf8");
// 有了这几个文件夹，系统才知道应用有哪些语言，自带的菜单项（拷贝、隐藏、退出等）也跟着换
addLanguages(resources, "InfoPlist", {
  NSLocalNetworkUsageDescription: [localNetwork, "Used to find and connect to your NIO Mate server at home."],
});
fs.writeFileSync(path.join(resources, "PkgInfo"), "APPL????", "utf8");

addWidget({ contents, mainBin, id: appId, name: appName, version });

// Ad-hoc signed: there is no Developer ID. The widget is signed already.
execFileSync("codesign", ["--force", "--sign", "-", "--identifier", appId, appDir], { stdio: "inherit" });
execFileSync("codesign", ["--verify", "--deep", "--strict", appDir], { stdio: "inherit" });
console.log("codesign ad-hoc verify: OK");

console.log("Bundled:", appDir);
