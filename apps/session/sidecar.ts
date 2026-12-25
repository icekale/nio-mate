import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { createAppServices } from "../../scripts/app-server.js";
import { enqueueDesktopNotification } from "../../scripts/desktop-notify.js";
import { getVehicleFile } from "../../scripts/paths.js";
import { setStockWatchAlertHandler } from "../../scripts/stock-watch.js";
import { dispatchVehicleAlerts, setVehicleAlertHandler } from "../../scripts/vehicle-alerts.js";
import { enrichVehicleFromExtraApis } from "../../scripts/vehicle-extra.js";
import { NioSession, setDesktopSession } from "../../scripts/nio-session.js";
import { AccountStore, type SavedAccount } from "./storage.js";

const host = "127.0.0.1";
const port = Number(process.env.NIO_SIDECAR_PORT ?? 17862);
const dataRoot = process.env.NIO_DATA_DIR?.trim() || "/data";
const keysDir = process.env.NIO_KEYS_DIR?.trim() || "/keys";
const sessionFile = path.join(dataRoot, "session.enc");
let store: AccountStore | undefined;

let services: ReturnType<typeof createAppServices> | undefined;
let profile = "";
let mtime = -1;

function readAccount(): SavedAccount | null {
  if (!fs.existsSync(sessionFile)) return null;
  try {
    if (!store) store = new AccountStore(sessionFile, path.join(keysDir, "session.key"));
    const stat = fs.statSync(sessionFile);
    if (stat.mtimeMs === mtime) return null;
    mtime = stat.mtimeMs;
    return store.read();
  } catch {
    return null;
  }
}

function apply(account: SavedAccount | null) {
  const login = account && account.result !== "reauth" ? account.login : null;
  const session = new NioSession(async () => null, () => {});
  if (login) session.restore(login);
  setDesktopSession(login ? session : null);
  if (login) process.env.NIO_APP_MODE = "docker";
  const nextProfile = login?.profile ?? "";
  if (extraTimer) { clearInterval(extraTimer); extraTimer = undefined; }
  if (!nextProfile) {
    services?.stop();
    services = undefined;
    profile = "";
    return;
  }
  if (services && nextProfile === profile) return;
  if (extraTimer) { clearInterval(extraTimer); extraTimer = undefined; }
  services?.stop();
  profile = nextProfile;
  const envFile = process.env.NIO_SIDECAR_ENV_FILE?.trim()
    || path.join(dataRoot, "profiles", nextProfile, "config.env");
  services = createAppServices({
    staticDir: process.env.NIO_WEB_DIR?.trim() || "/app/web",
    dataDir: path.join(dataRoot, "data"),
    envFile,
    enableScheduler: true,
    deferInitialTick: true,
    skipVehicleScheduler: true,
    onDataUpdated: () => {},
  });
  // The Rust daemon owns vehicle polling and renewal; the sidecar still needs
  // the change-order schedule and the extra journey/daily APIs that the Rust
  // poller does not call.
  const created = services;
  created.rescheduleChange(true);
  void refreshExtra(created);
  extraTimer = setInterval(() => void refreshExtra(created), EXTRA_INTERVAL_MS);
  extraTimer.unref?.();
}

setStockWatchAlertHandler((items) => {
  for (const item of items) {
    const title = item.name + (item.status === "in_stock" ? " 有货" : " 库存更新");
    const body = item.status !== "in_stock"
      ? item.label
      : item.goodsName
        ? `${item.goodsName} 现在有货了`
        : "监控的商品现在有货了";
    enqueueDesktopNotification(title, body, "stock");
  }
});

setVehicleAlertHandler((alerts) => {
  for (const alert of alerts) enqueueDesktopNotification(alert.title, alert.body, "vehicle");
});

const EXTRA_INTERVAL_MS = 10 * 60_000;
let extraTimer: ReturnType<typeof setInterval> | undefined;

async function refreshExtra(owner: ReturnType<typeof createAppServices>) {
  if (services !== owner) return;
  try {
    await enrichVehicleFromExtraApis({});
  } catch (err) {
    console.warn("[nio-sidecar] extra refresh failed", err instanceof Error ? err.message : err);
  }
  // Rust daemon owns vehicle polling, so evaluate vehicle alerts from the shared snapshot here.
  try {
    const raw = JSON.parse(fs.readFileSync(getVehicleFile(), "utf8")) as unknown;
    dispatchVehicleAlerts(raw);
  } catch {
    /* no snapshot yet */
  }
}

// Initial session load, then poll the encrypted session for updates written by the Rust daemon.
apply(readAccount());
setInterval(() => {
  let changed = false;
  try {
    const stat = fs.statSync(sessionFile);
    if (stat.mtimeMs !== mtime) {
      mtime = stat.mtimeMs;
      changed = true;
    }
  } catch {
    if (mtime !== 0) {
      mtime = 0;
      changed = true;
    }
  }
  if (changed) {
    const account = readAccount();
    if (account !== null || !fs.existsSync(sessionFile)) apply(account);
  }
}, 2000).unref();

const server = http.createServer((req, res) => {
  if (!services) {
    res.writeHead(503, { "Content-Type": "application/json; charset=utf-8" });
    res.end(JSON.stringify({ ok: false, error: "sidecar_not_ready" }));
    return;
  }
  void services.handle(req, res);
});
server.listen(port, host, () => {
  console.log(`[nio-sidecar] listening on http://${host}:${port}`);
});
process.once("SIGTERM", () => {
  services?.stop();
  server.close(() => process.exit(0));
});
