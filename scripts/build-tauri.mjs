import * as esbuild from "esbuild";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const resources = path.join(root, "src-tauri", "resources");
const dist = path.join(root, "dist");
const loginDist = path.join(root, "src-tauri", "dist");

fs.mkdirSync(resources, { recursive: true });
fs.mkdirSync(dist, { recursive: true });

// 1. Bundle the Node sidecar and protocol-login helper used by the desktop shell.
await esbuild.build({
  entryPoints: [path.join(root, "apps/session/sidecar.ts"), path.join(root, "apps/session/protocol-login.ts")],
  bundle: true,
  platform: "node",
  target: "node22",
  format: "cjs",
  outdir: resources,
  outExtension: { ".js": ".cjs" },
  external: ["playwright-core"],
  logLevel: "warning",
});

// 2. Copy the desktop login surface into dist (dev) and resources/web (bundled .app).
for (const name of ["login.html", "login.css", "login.js"]) {
  fs.copyFileSync(path.join(loginDist, name), path.join(dist, name));
}
const webOut = path.join(resources, "web");
fs.rmSync(webOut, { recursive: true, force: true });
fs.cpSync(dist, webOut, { recursive: true });

// 3. Keep the native tray icon in resources for the bundler.
const trayIconDir = path.join(resources, "icons");
fs.mkdirSync(trayIconDir, { recursive: true });
for (const name of ["trayTemplate.png", "trayTemplate@2x.png"]) {
  const src = path.join(root, "src-tauri", "icons", name);
  if (fs.existsSync(src)) fs.copyFileSync(src, path.join(trayIconDir, name));
}

console.log("Tauri resources ready:", resources);
