import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const resources = path.join(root, "src-tauri", "resources");
const dist = path.join(root, "dist");
const loginDist = path.join(root, "src-tauri", "dist");

fs.mkdirSync(resources, { recursive: true });
// Always built again: pages left over from an earlier build once ended up in the app unnoticed.
execFileSync("npx", ["vite", "build", "--logLevel", "error"], { cwd: root, stdio: "inherit" });

// 1. The desktop embeds two pages of the web dashboard.
const web = path.join(root, "apps", "web");
fs.cpSync(path.join(web, "modules"), path.join(dist, "modules"), {
  recursive: true, filter: file => !file.endsWith(".d.ts"),
});
fs.copyFileSync(path.join(web, "tokens.css"), path.join(dist, "tokens.css"));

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
