import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const source = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "apps", "mac-widget");
const run = (command, args) => execFileSync(command, args, { stdio: "inherit" });
const plist = body => `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
${body}
</dict>
</plist>
`;

/**
 * Builds the system widgets (apps/mac-widget) into an app, for the processors its main program is
 * for, and signs them. Sign the app afterwards, without --deep: that would take away the
 * entitlements, and macOS does not start a widget without a sandbox.
 *
 * Needs only the Xcode command line tools. They lack the tool that writes Metadata.appintents, by
 * which macOS knows that a car can be chosen, so it is kept in the source: change it there too when
 * CarIntent or its parameter change.
 */
export function addWidget({ contents, mainBin, id, name, version }) {
  const appex = path.join(contents, "PlugIns", "NIOMateWidget.appex");
  const inside = path.join(appex, "Contents");
  const frameworks = path.join(contents, "Frameworks");
  for (const dir of [path.join(inside, "MacOS"), path.join(inside, "Resources"), frameworks]) fs.mkdirSync(dir, { recursive: true });

  const archs = execFileSync("lipo", ["-archs", mainBin], { encoding: "utf8" }).trim().split(/\s+/);
  const compile = (out, args) => {
    const parts = archs.map(arch => `${out}.${arch}`);
    archs.forEach((arch, at) => run("swiftc", ["-target", `${arch}-apple-macos14.0`, "-O", "-parse-as-library", ...args, "-o", parts[at]]));
    run("lipo", ["-create", ...parts, "-output", out]);
    for (const part of parts) fs.rmSync(part);
  };
  compile(path.join(inside, "MacOS", "NIOMateWidget"), ["-application-extension", "-module-name", "NIOMateWidget",
    path.join(source, "Widget.swift"), "-Xlinker", "-e", "-Xlinker", "_NSExtensionMain"]);
  const reload = path.join(frameworks, "libReloadWidgets.dylib");
  compile(reload, ["-emit-library", "-module-name", "ReloadWidgets", path.join(source, "Reload.swift"),
    "-Xlinker", "-install_name", "-Xlinker", "@rpath/libReloadWidgets.dylib"]);

  fs.cpSync(path.join(source, "Metadata.appintents"), path.join(inside, "Resources", "Metadata.appintents"), { recursive: true });
  fs.writeFileSync(path.join(inside, "Info.plist"), plist(`  <key>CFBundleName</key><string>NIOMateWidget</string>
  <key>CFBundleDisplayName</key><string>${name}</string>
  <key>CFBundleIdentifier</key><string>${id}.widget</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
  <key>CFBundleExecutable</key><string>NIOMateWidget</string>
  <key>CFBundlePackageType</key><string>XPC!</string>
  <key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSExtension</key>
  <dict><key>NSExtensionPointIdentifier</key><string>com.apple.widgetkit-extension</string></dict>`));

  // It may read what the app wrote for it, and nothing else: no network, no login, no records.
  const entitlements = path.join(contents, "widget.entitlements");
  fs.writeFileSync(entitlements, plist(`  <key>com.apple.security.app-sandbox</key><true/>
  <key>com.apple.security.temporary-exception.files.home-relative-path.read-only</key>
  <array><string>/Library/Application Support/${id}/system-widget/</string></array>`));
  run("codesign", ["--force", "--sign", "-", reload]);
  run("codesign", ["--force", "--sign", "-", "--entitlements", entitlements, appex]);
  fs.rmSync(entitlements);
}
