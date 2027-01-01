import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const resources = path.join(root, "src-tauri", "resources");
const dist = path.join(root, "dist");
const loginDist = path.join(root, "src-tauri", "dist");

// Emptied first, or files from an earlier build end up in the app.
fs.rmSync(resources, { recursive: true, force: true });
fs.mkdirSync(resources, { recursive: true });
// Always built again: pages left over from an earlier build once ended up in the app unnoticed.
execFileSync("npx", ["vite", "build", "--logLevel", "error"], { cwd: root, stdio: "inherit" });

// 1. The desktop embeds two pages of the web dashboard.
const web = path.join(root, "apps", "web");
fs.cpSync(path.join(web, "modules"), path.join(dist, "modules"), {
  recursive: true, filter: file => !file.endsWith(".d.ts"),
});
for (const name of ["tokens.css", "skins.css", "skin.js", "access.js", "i18n.js"]) fs.copyFileSync(path.join(web, name), path.join(dist, name));
fs.cpSync(path.join(web, "lang"), path.join(dist, "lang"), { recursive: true });

// 2. Copy the desktop login surface into dist (dev) and resources/web (bundled .app).
for (const name of ["login.html", "login.css", "login.js"]) {
  fs.copyFileSync(path.join(loginDist, name), path.join(dist, name));
}
const webOut = path.join(resources, "web");
fs.cpSync(dist, webOut, { recursive: true });

console.log("Tauri resources ready:", resources);
