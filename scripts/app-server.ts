import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { config as loadEnv } from "dotenv";
import {
  getChangeFile, getChangeLedgerFile, getChangeLedgerStateFile, getChangeMetaFile,
  getCheckinFile, getCheckinHistoryFile, getCheckinMetaFile, getDailyFile, getDailyHistoryFile,
  getDataDir, getFetchLogFile, getHistoryFile, getJourneyFile, getJourneyHistoryFile,
  getPowerFile, getVehicleFile, getVehicleMetaFile, getWelfareFile,
} from "./paths.js";
import { handleConfigRequest } from "./env-config-api.js";
import { getCardLayoutFile, handleCardLayoutRequest } from "./card-layout-api.js";
import { analyticsSummary, pruneVehicleSnapshots, readCheckinHistory } from "./analytics-store.js";
import { activeSession } from "./nio-session.js";
import { runCheckinIfDue, runCheckinForce, startDailyCheckinScheduler } from "./fetch-checkin.js";
import { readWelfareSnapshot, runWelfareOnce, startWelfareScheduler } from "./fetch-welfare.js";
import {
  isFetchRunning,
  setOnChangeFetchComplete,
  setOnVehicleFetchComplete,
  startDualFetchScheduler,
  triggerFetch,
  type FetchSlot,
} from "./fetch-server.js";
import { getChangePollIntervalSec, getVehiclePollInfo, getVehiclePollIntervalSec } from "./poll-interval.js";
import { appendFetchLog, getFetchLogSnapshot } from "./fetch-log.js";
import { authSlotSnapshot } from "./auth-slots.js";
import { applyQuickAuth, applySlotAuth } from "./quick-auth.js";
import { amapReverseGeocode, isAmapGeocodeConfigured } from "./amap-geocode.js";
import { getStorageFilesSnapshot } from "./storage-files.js";
import { handleStockWatchRequest, setStockWatchSchedulerHooks } from "./stock-watch-api.js";
import { startStockWatchScheduler } from "./stock-watch.js";
import { handleVehiclePhotoRequest } from "./vehicle-photos.js";
import { buildTrayDashboard } from "./tray-panel.js";
import {
  listDrives, listSoftwareUpdates, listVehicleStates, readCarSettings, readGlobalSettings,
  saveCarSettings, saveGlobalSettings,
} from "./vehicle-log.js";
const MIME: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".webp": "image/webp",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
};

function json(res: http.ServerResponse, status: number, body: unknown): void {
  res.writeHead(status, { "Content-Type": "application/json; charset=utf-8" });
  res.end(JSON.stringify(body));
}

function noCache(res: http.ServerResponse): void {
  res.setHeader("Cache-Control", "no-store, no-cache, must-revalidate");
}

function serveFile(res: http.ServerResponse, filePath: string): boolean {
  if (!fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) return false;
  const ext = path.extname(filePath).toLowerCase();
  res.writeHead(200, {
    "Content-Type": MIME[ext] ?? "application/octet-stream",
    "Cross-Origin-Resource-Policy": "same-origin",
  });
  fs.createReadStream(filePath).pipe(res);
  return true;
}

function currentProfileName(): string {
  return activeSession()?.login?.profile ?? "local";
}

function backupTargets(): Record<string, string> {
  return {
    "vehicle.json": getVehicleFile(),
    "history.json": getHistoryFile(),
    "last-fetch.json": getVehicleMetaFile(),
    "change.json": getChangeFile(),
    "last-fetch-change.json": getChangeMetaFile(),
    "change-ledger.json": getChangeLedgerFile(),
    "change-ledger-state.json": getChangeLedgerStateFile(),
    "checkin.json": getCheckinFile(),
    "checkin-history.json": getCheckinHistoryFile(),
    "last-fetch-checkin.json": getCheckinMetaFile(),
    "welfare.json": getWelfareFile(),
    "daily.json": getDailyFile(),
    "daily-history.json": getDailyHistoryFile(),
    "journey.json": getJourneyFile(),
    "journey-history.json": getJourneyHistoryFile(),
    "power.json": getPowerFile(),
    "card-layout.json": getCardLayoutFile(getDataDir()),
    "fetch-log.json": getFetchLogFile(),
  };
}

function readBackupBundle(): { format: string; version: number; exportedAt: number; files: Record<string, unknown> } {
  const files: Record<string, unknown> = {};
  for (const [name, file] of Object.entries(backupTargets())) {
    try {
      if (fs.existsSync(file) && fs.statSync(file).size <= 20_000_000) {
        files[name] = JSON.parse(fs.readFileSync(file, "utf8"));
      }
    } catch { /* 跳过无法解析的文件 */ }
  }
  return { format: "nio-mate-backup", version: 1, exportedAt: Date.now(), files };
}

function readBodyLimited(req: http.IncomingMessage, limit = 20_000_000): Promise<string> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    let size = 0;
    req.on("data", (chunk: Buffer) => {
      size += chunk.length;
      if (size > limit) { reject(new Error("备份文件过大")); req.destroy(); return; }
      chunks.push(chunk);
    });
    req.on("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
    req.on("error", reject);
  });
}

function writeJsonAtomic(file: string, value: unknown): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const temp = `${file}.${process.pid}.${Math.random().toString(36).slice(2)}.tmp`;
  try {
    fs.writeFileSync(temp, JSON.stringify(value));
    fs.renameSync(temp, file);
  } catch (err) {
    try { fs.unlinkSync(temp); } catch { /* ignore */ }
    throw err;
  }
}

function restoreBackupBundle(body: unknown): string[] {
  if (!body || typeof body !== "object") throw new Error("备份格式不正确");
  const files = (body as { files?: unknown }).files;
  if (!files || typeof files !== "object" || Array.isArray(files)) throw new Error("备份缺少 files");
  const targets = backupTargets();
  const imported: string[] = [];
  for (const [name, value] of Object.entries(files as Record<string, unknown>)) {
    if (!Object.hasOwn(targets, name)) continue;
    if (value === null || typeof value !== "object") continue;
    if (name === "fetch-log.json" && !Array.isArray(value)) continue;
    writeJsonAtomic(targets[name], value);
    imported.push(name);
  }
  if (imported.length === 0) throw new Error("备份中没有可恢复的数据");
  return imported;
}

export interface AppServerOptions {
  port?: number;
  host?: string;
  staticDir: string;
  dataDir: string;
  envFile: string;
  enableScheduler?: boolean;
  deferInitialTick?: boolean;
  onDataUpdated?: () => void;
}

export interface AppServerHandle {
  port: number;
  close: () => Promise<void>;
  isWriting: () => boolean;
  reschedule: () => void;
  rescheduleVehicle: (immediate?: boolean) => void;
  armChangeSchedule: () => void;
  rescheduleCheckin: () => void;
  rescheduleWelfare: () => void;
}

export function createAppServices(opts: AppServerOptions) {
  process.env.NIO_DATA_DIR = opts.dataDir;
  process.env.NIO_ENV_FILE = opts.envFile;
  fs.mkdirSync(getDataDir(), { recursive: true });
  loadEnv({ path: opts.envFile, override: true });
  // 启动时执行一次快照保留策略：7 天全量、7–90 天按天去重、90 天以上聚合后清理
  pruneVehicleSnapshots();

  const getVehicleIntervalSec = () =>
    getVehiclePollIntervalSec(process.env as Record<string, string>, getDataDir());
  const getChangeIntervalSec = () =>
    getChangePollIntervalSec(process.env as Record<string, string>);

  const notify = () => opts.onDataUpdated?.();
  const getVehicleScheduleDetail = () => {
    const info = getVehiclePollInfo(process.env as Record<string, string>, getDataDir());
    return `策略 ${info.reasonLabel} · 间隔 ${info.intervalSec}s`;
  };

  const scheduler = opts.enableScheduler
    ? startDualFetchScheduler({
        getVehicleIntervalSec,
        getChangeIntervalSec,
        getVehicleScheduleDetail,
        deferInitialTick: opts.deferInitialTick ?? false,
      })
    : null;

  const checkinScheduler = opts.enableScheduler
    ? startDailyCheckinScheduler(notify)
    : null;

  const stockWatchScheduler = opts.enableScheduler
    ? startStockWatchScheduler({ onComplete: notify })
    : null;

  const welfareScheduler = opts.enableScheduler
    ? startWelfareScheduler(notify)
    : null;
  if (stockWatchScheduler) {
    setStockWatchSchedulerHooks({ reschedule: stockWatchScheduler.reschedule });
  }

  if (opts.enableScheduler) {
    setOnVehicleFetchComplete(() => {
      notify();
      void runCheckinIfDue().then(ran => { if (ran) notify(); });
    });
    setOnChangeFetchComplete(notify);
  }

  let writes = 0;
  const handle = async (req: http.IncomingMessage, res: http.ServerResponse) => {
    const method = req.method ?? "GET";
    const url = req.url ?? "/";
    const pathname = url.split("?")[0];
    const write = method !== "GET" && method !== "HEAD";
    if (write) writes++;
    try {
      if (pathname === "/health") {
        json(res, 200, { ok: true, running: isFetchRunning(), at: Date.now() });
        return;
      }

      if (pathname === "/api/fetch-log" || pathname === "/fetch-log") {
        noCache(res);
        json(res, 200, getFetchLogSnapshot(isFetchRunning()));
        return;
      }

      if (pathname === "/api/storage-files") {
        noCache(res);
        json(res, 200, getStorageFilesSnapshot(getDataDir(), opts.envFile));
        return;
      }

      if (pathname === "/api/checkin-history" && method === "GET") {
        noCache(res);
        const profileName = currentProfileName();
        let history = readCheckinHistory(profileName);
        if (history.length === 0) {
          try {
            const raw = JSON.parse(fs.readFileSync(getCheckinHistoryFile(), "utf8")) as Array<Record<string, unknown>>;
            if (Array.isArray(raw)) history = raw.map((row) => ({
              day: String(row.day), checkedIn: row.checked_in === true,
              continuousDays: Number(row.continuous_days ?? 0), source: String(row.source ?? ""),
              at: Number(row.at ?? 0),
            }));
          } catch { /* 尚无历史 */ }
        }
        json(res, 200, { ok: true, history, summary: analyticsSummary(profileName) });
        return;
      }

      if (pathname === "/api/tray" && method === "GET") {
        noCache(res);
        json(res, 200, buildTrayDashboard({ dataDir: getDataDir(), envFile: opts.envFile }));
        return;
      }

      if (pathname === "/api/analytics" && method === "GET") {
        noCache(res);
        json(res, 200, { ok: true, summary: analyticsSummary(currentProfileName()) });
        return;
      }

      if (pathname === "/api/drives" && method === "GET") {
        noCache(res);
        const vehicleId = activeSession()?.login?.vehicleId ?? "default";
        json(res, 200, { ok: true, drives: listDrives(currentProfileName(), vehicleId) });
        return;
      }

      if (pathname === "/api/vehicle-states" && method === "GET") {
        noCache(res);
        const vehicleId = activeSession()?.login?.vehicleId ?? "default";
        json(res, 200, { ok: true, states: listVehicleStates(currentProfileName(), vehicleId) });
        return;
      }

      if (pathname === "/api/software-updates" && method === "GET") {
        noCache(res);
        const vehicleId = activeSession()?.login?.vehicleId ?? "default";
        json(res, 200, { ok: true, updates: listSoftwareUpdates(currentProfileName(), vehicleId) });
        return;
      }

      if (pathname === "/api/car-settings") {
        noCache(res);
        const vehicleId = activeSession()?.login?.vehicleId ?? "default";
        if (method === "GET") {
          json(res, 200, { ok: true, settings: readCarSettings(currentProfileName(), vehicleId) });
          return;
        }
        if (method === "PUT" || method === "POST") {
          try {
            const body = JSON.parse((await readBodyLimited(req, 64 * 1024)) || "{}") as Record<string, unknown>;
            const patch: { usableKwh?: number; lfpBattery?: boolean; preferredRange?: "rated" | "ideal" } = {};
            if (typeof body.usableKwh === "number" && Number.isFinite(body.usableKwh) && body.usableKwh > 0 && body.usableKwh < 1000) {
              patch.usableKwh = body.usableKwh;
            }
            if (typeof body.lfpBattery === "boolean") patch.lfpBattery = body.lfpBattery;
            if (body.preferredRange === "rated" || body.preferredRange === "ideal") patch.preferredRange = body.preferredRange;
            json(res, 200, { ok: true, settings: saveCarSettings(currentProfileName(), vehicleId, patch) });
          } catch (err) {
            json(res, 400, { ok: false, error: err instanceof Error ? err.message : "保存设置失败" });
          }
          return;
        }
      }

      if (pathname === "/api/global-settings") {
        noCache(res);
        if (method === "GET") {
          json(res, 200, { ok: true, settings: readGlobalSettings() });
          return;
        }
        if (method === "PUT" || method === "POST") {
          try {
            const body = JSON.parse((await readBodyLimited(req, 64 * 1024)) || "{}") as Record<string, unknown>;
            const patch: Record<string, string> = {};
            if (body.unitOfLength === "km" || body.unitOfLength === "mi") patch.unitOfLength = body.unitOfLength;
            if (body.unitOfTemperature === "C" || body.unitOfTemperature === "F") patch.unitOfTemperature = body.unitOfTemperature;
            if (body.preferredRange === "rated" || body.preferredRange === "ideal") patch.preferredRange = body.preferredRange;
            if (body.themeMode === "light" || body.themeMode === "system" || body.themeMode === "dark") patch.themeMode = body.themeMode;
            if (typeof body.language === "string" && body.language.trim()) patch.language = body.language.trim();
            json(res, 200, { ok: true, settings: saveGlobalSettings(patch as never) });
          } catch (err) {
            json(res, 400, { ok: false, error: err instanceof Error ? err.message : "保存设置失败" });
          }
          return;
        }
      }

      if (pathname === "/api/welfare" && method === "GET") {
        noCache(res);
        json(res, 200, { ok: true, welfare: readWelfareSnapshot() });
        return;
      }

      if (pathname === "/api/welfare/refresh" && method === "POST") {
        noCache(res);
        try {
          const welfare = await runWelfareOnce();
          notify();
          json(res, 200, { ok: true, welfare });
        } catch (err) {
          json(res, 400, { ok: false, error: err instanceof Error ? err.message : "福利检查失败" });
        }
        return;
      }

      if (pathname === "/api/backup" && method === "GET") {
        noCache(res);
        json(res, 200, { ok: true, ...readBackupBundle() });
        return;
      }

      if (pathname === "/api/backup" && method === "POST") {
        noCache(res);
        try {
          const body = JSON.parse(await readBodyLimited(req) || "{}") as unknown;
          const imported = restoreBackupBundle(body);
          notify();
          json(res, 200, { ok: true, imported });
        } catch (err) {
          json(res, 400, { ok: false, error: err instanceof Error ? err.message : "恢复失败" });
        }
        return;
      }

      if (await handleStockWatchRequest(req, res, pathname, method)) {
        return;
      }

      if (await handleVehiclePhotoRequest(req, res, pathname, method, getDataDir())) {
        return;
      }

      if (pathname === "/api/auth-slots" && method === "GET") {
        noCache(res);
        json(res, 200, { ok: true, slots: authSlotSnapshot() });
        return;
      }

      if (pathname === "/api/quick-auth" && method === "POST") {
        noCache(res);
        let text = "";
        let slot = "";
        let url = "";
        let token = "";
        try {
          // 粘贴的 URL / Token 加起来远小于 1 MB，超限直接拒绝
          const body = JSON.parse((await readBodyLimited(req, 1024 * 1024)) || "{}") as {
            text?: unknown;
            slot?: unknown;
            url?: unknown;
            token?: unknown;
          };
          text = typeof body.text === "string" ? body.text : "";
          slot = typeof body.slot === "string" ? body.slot : "";
          url = typeof body.url === "string" ? body.url : "";
          token = typeof body.token === "string" ? body.token : "";
        } catch {
          json(res, 400, { ok: false, error: "请求格式不对" });
          return;
        }
        if (!text.trim() && !slot) {
          json(res, 400, { ok: false, error: "请先选中失效的接口，再填写地址和 Bearer Token" });
          return;
        }
        const result = text.trim() ? applyQuickAuth(text) : applySlotAuth({ slot, url, token });
        if (!result.ok) {
          json(res, 400, { ok: false, error: result.warnings.join("；") || "没有可用的内容", result });
          return;
        }
        appendFetchLog(
          "vehicle",
          "info",
          `快速更新 · ${[
            result.tokenUpdated ? "Token" : null,
            ...result.updated,
            result.power ? `加电 ${result.power}` : null,
          ]
            .filter(Boolean)
            .join(" · ")}`,
        );
        const runs: Record<string, string> = {};
        for (const target of ["vehicle", "change"] as const) {
          try {
            await triggerFetch(target);
            runs[target] = "ok";
          } catch (err) {
            runs[target] = err instanceof Error ? err.message : String(err);
          }
        }
        scheduler?.rescheduleChange(false);
        notify();
        json(res, 200, { ok: true, result, runs });
        return;
      }

      if (pathname === "/api/geocode/reverse" && method === "GET") {
        noCache(res);
        const query = new URL(url, "http://local").searchParams;
        const lat = Number(query.get("lat"));
        const lng = Number(query.get("lng"));
        if (!Number.isFinite(lat) || !Number.isFinite(lng)) {
          json(res, 400, { ok: false, error: "invalid_lat_lng" });
          return;
        }

        const key = process.env.NIO_AMAP_WEB_SERVICE_KEY?.trim();
        if (!isAmapGeocodeConfigured(process.env as Record<string, string>)) {
          json(res, 404, { ok: false, error: "amap_not_configured" });
          return;
        }

        try {
          const address = await amapReverseGeocode(lng, lat, key!);
          if (!address) {
            json(res, 502, { ok: false, error: "amap_geocode_failed" });
            return;
          }
          json(res, 200, { ok: true, provider: "amap", address });
        } catch (err) {
          const message = err instanceof Error ? err.message : String(err);
          json(res, 500, { ok: false, error: message });
        }
        return;
      }

      if (pathname.startsWith("/data/")) {
        const name = pathname.slice("/data/".length).replace(/\.\./g, "");
        const filePath = name === "checkin.json" ? getCheckinFile()
          : name === "last-fetch-checkin.json" ? getCheckinMetaFile()
            : name === "welfare.json" ? getWelfareFile() : path.join(getDataDir(), name);
        noCache(res);
        if (!serveFile(res, filePath)) {
          json(res, 404, { ok: false, error: "not_found" });
        }
        return;
      }

      if (pathname === "/api/card-layout") {
        noCache(res);
        const handled = await handleCardLayoutRequest(req, res, method, getCardLayoutFile(getDataDir()));
        if (handled) return;
      }

      const apiPath =
        pathname === "/api/config" || pathname.startsWith("/api/config/")
          ? pathname.replace(/^\/api/, "")
          : pathname;

      if (apiPath === "/config" || apiPath.startsWith("/config/")) {
        const handled = await handleConfigRequest(req, res, apiPath, method);
        if (handled && method === "PUT" && apiPath.startsWith("/config/")) {
          loadEnv({ path: opts.envFile, override: true });
          if (apiPath === "/config/vehicle") {
            scheduler?.rescheduleVehicle(process.env.NIO_APP_MODE !== "docker");
            checkinScheduler?.reschedule();
            welfareScheduler?.reschedule();
          } else if (apiPath === "/config/change") {
            scheduler?.rescheduleChange();
          }
          notify();
        }
        if (!handled) json(res, 404, { ok: false, error: "not_found" });
        return;
      }

      let slot: FetchSlot | null = null;
      if ((pathname === "/trigger" || pathname === "/api/fetch-now") && method === "POST") {
        slot = "all";
      }
      if ((pathname === "/trigger/vehicle" || pathname === "/api/fetch-vehicle") && method === "POST") {
        slot = "vehicle";
      }
      if ((pathname === "/trigger/change" || pathname === "/api/fetch-change") && method === "POST") {
        slot = "change";
      }
      if ((pathname === "/trigger/checkin" || pathname === "/api/fetch-checkin") && method === "POST") {
        try {
          await runCheckinForce(req.headers["x-nio-checkin"] === "submit");
          notify();
          json(res, 200, { ok: true, target: "checkin", at: Date.now() });
        } catch (err) {
          const message = err instanceof Error ? err.message : String(err);
          json(res, 500, { ok: false, target: "checkin", error: message });
        }
        return;
      }

      if (slot) {
        try {
          await triggerFetch(slot);
          notify();
          json(res, 200, { ok: true, target: slot, at: Date.now() });
        } catch (err) {
          const message = err instanceof Error ? err.message : String(err);
          json(res, 500, { ok: false, target: slot, error: message });
        }
        return;
      }

      if (method !== "GET" && method !== "HEAD") {
        json(res, 405, { ok: false, error: "method_not_allowed" });
        return;
      }

      if (pathname.startsWith("/api/")) {
        json(res, 404, { ok: false, error: "not_found" });
        return;
      }
      let filePath = path.join(opts.staticDir, pathname === "/" ? "index.html" : pathname);
      if (!path.resolve(filePath).startsWith(path.resolve(opts.staticDir) + path.sep)) {
        json(res, 403, { ok: false, error: "forbidden" });
        return;
      }

      if (!fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
        filePath = path.join(opts.staticDir, "index.html");
      }

      if (!serveFile(res, filePath)) {
        json(res, 404, { ok: false, error: "not_found" });
      }
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      console.error("[app-server]", pathname, method, message);
      if (!res.headersSent) json(res, 500, { ok: false, error: "internal_error" });
    } finally {
      if (write) writes--;
    }
  };

  return {
    handle,
    isWriting: () => writes > 0,
    stop: () => {
      setOnVehicleFetchComplete(null);
      setOnChangeFetchComplete(null);
      scheduler?.stop();
      checkinScheduler?.stop();
      stockWatchScheduler?.stop();
      welfareScheduler?.stop();
    },
    reschedule: () => {
      scheduler?.reschedule();
      checkinScheduler?.reschedule();
      welfareScheduler?.reschedule();
    },
    rescheduleVehicle: (immediate = true) => scheduler?.rescheduleVehicle(immediate),
    armChangeSchedule: () => scheduler?.armChangeSchedule(),
    rescheduleCheckin: () => checkinScheduler?.reschedule(),
    rescheduleWelfare: () => welfareScheduler?.reschedule(),
  };
}

export async function startAppServer(opts: AppServerOptions): Promise<AppServerHandle> {
  const services = createAppServices(opts);
  const host = opts.host ?? "127.0.0.1";

  const server = http.createServer((req, res) => {
    const origin = req.headers.origin;
    if (host === "127.0.0.1" && (req.headers.host !== `${host}:${req.socket.localPort}` || (origin && origin !== `http://${req.headers.host}`))) {
      json(res, 403, { ok: false, error: "forbidden" });
      return;
    }
    void services.handle(req, res);
  });

  const preferredPort = opts.port ?? 0;
  let port = preferredPort;

  await new Promise<void>((resolve, reject) => {
    const onError = (err: NodeJS.ErrnoException) => {
      if (err.code === "EADDRINUSE" && preferredPort !== 0) {
        server.removeListener("error", onError);
        server.listen(0, host, () => resolve());
        return;
      }
      reject(err);
    };
    server.once("error", onError);
    server.listen(preferredPort, host, () => {
      server.removeListener("error", onError);
      resolve();
    });
  });

  const addr = server.address();
  port = typeof addr === "object" && addr ? addr.port : port;
  if (port !== preferredPort) {
    console.warn(`[app-server] 端口 ${preferredPort} 被占用，改用 ${port}`);
  }

  console.log(`[app-server] started on ${host}:${port}`);

  return {
    port,
    isWriting: services.isWriting,
    close: () =>
      new Promise((resolve, reject) => {
        services.stop();
        server.close((err) => (err ? reject(err) : resolve()));
      }),
    reschedule: services.reschedule,
    rescheduleVehicle: services.rescheduleVehicle,
    armChangeSchedule: services.armChangeSchedule,
    rescheduleCheckin: services.rescheduleCheckin,
    rescheduleWelfare: services.rescheduleWelfare,
  };
}
