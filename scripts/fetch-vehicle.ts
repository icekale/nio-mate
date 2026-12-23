import fs from "node:fs";
import path from "node:path";
import { config as loadEnv } from "dotenv";
import { fetchFromApi, loadFetchConfig } from "./nio-api.js";
import {
  getDataDir,
  getHistoryFile,
  getProjectRoot,
  getVehicleFile,
  getVehicleMetaFile,
} from "./paths.js";
import { syncPublicData } from "./sync-public-data.js";
import { isDirectCliInvocation } from "./cli-main.js";
import { appendFetchLog } from "./fetch-log.js";
import { buildApiRequestDetail, vehicleErrorDetail, vehicleSuccessDetail } from "./fetch-log-detail.js";
import { persistCheckinFromPayload } from "./fetch-checkin.js";
import { normalizeRvsVehiclePayload } from "./nio-rvs.js";
import { writeJsonAtomic } from "./atomic-write.js";
import { VehicleAccessError, widgetUrl } from "./nio-desktop-api.js";
import { activeSession } from "./nio-session.js";
import { recordAuthSlot } from "./auth-slots.js";
import { recordVehicleSnapshot } from "./analytics-store.js";
import { recordVehicleLog } from "./vehicle-log.js";
import { syncEnergyFromPositions } from "./energy-log.js";
import { dispatchVehicleAlerts } from "./vehicle-alerts.js";
import { enrichVehicleFromExtraApis } from "./vehicle-extra.js";
import { extractErrorKind } from "../src/lib/nio-api-errors.js";
import type { NioErrorKind } from "../src/lib/nio-api-errors.js";
import {
  appendSnapshotHistory,
  HISTORY_MAX_POINTS,
  snapshotFromResponse,
  type VehicleSnapshot,
} from "../src/lib/vehicle.js";

function normalizePayload(payload: Record<string, unknown>): Record<string, unknown> {
  return normalizeRvsVehiclePayload(payload) as Record<string, unknown>;
}

export function matchesVehicle(payload: Record<string, unknown>, expected: string, requireId: boolean) {
  const data = payload.data as { vehicle_id?: string; status?: { vehicle_id?: string } } | undefined;
  const ids = [data?.vehicle_id, data?.status?.vehicle_id].filter(Boolean);
  return (!requireId || ids.length > 0) && ids.every(id => id === expected);
}

function snapshotFromPayload(payload: Record<string, unknown>): VehicleSnapshot {
  return snapshotFromResponse(payload as never);
}

function appendHistory(snapshot: VehicleSnapshot): void {
  const historyFile = getHistoryFile();
  let history: VehicleSnapshot[] = [];
  if (fs.existsSync(historyFile)) {
    history = JSON.parse(fs.readFileSync(historyFile, "utf8")) as VehicleSnapshot[];
  }
  history = appendSnapshotHistory(history, snapshot, HISTORY_MAX_POINTS);
  writeJsonAtomic(historyFile, history);
}

function writeMeta(ok: boolean, error?: string, errorKind?: NioErrorKind | null, source?: string): void {
  const dataDir = getDataDir();
  fs.mkdirSync(dataDir, { recursive: true });
  writeJsonAtomic(getVehicleMetaFile(), {
    ok,
    source,
    at: Date.now(),
    error: error ?? null,
    errorKind: errorKind ?? null,
  });
}

export async function persistVehicle(
  payload: Record<string, unknown>,
  slot: "widget" | "status",
  apiRequest: ReturnType<typeof buildApiRequestDetail> | null = null,
) {
  const normalized = normalizePayload(payload);
  const login = activeSession()?.login;
  if (login?.vehicleId && !matchesVehicle(normalized, login.vehicleId, slot === "widget" && login.cars.length > 1)) {
    throw new Error("车况与当前选车不匹配，请重新读取车辆列表");
  }
  const status = (normalized.data as { status?: { soc_status?: { soc?: number } } })?.status;
  const soc = status?.soc_status?.soc;
  if (typeof soc !== "number" || !Number.isFinite(soc) || soc < 0 || soc > 100) {
    throw new Error("本次未取得有效电量，保留上次采样");
  }
  const extraNotes = await enrichVehicleFromExtraApis(normalized);
  const snap = snapshotFromPayload(normalized);
  recordAuthSlot(slot, true);
  const profile = login?.profile || "local";
  const vehicleId = login?.vehicleId || "default";

  const dataDir = getDataDir();
  fs.mkdirSync(dataDir, { recursive: true });
  writeJsonAtomic(getVehicleFile(), normalized);
  if (apiRequest?.method !== "LOCAL") persistCheckinFromPayload(normalized, { source: "vehicle_widget" });
  appendHistory(snap);
  recordVehicleSnapshot({
    profile, vehicleId,
    ts: snap.ts, soc: snap.soc, range: snap.range, mileage: snap.mileage,
  });
  const rawStatus = (normalized.data as { status?: Record<string, unknown> } | undefined)?.status ?? {};
  const socStatus = (rawStatus.soc_status ?? {}) as Record<string, unknown>;
  const fotaStatus = (rawStatus.fota_status ?? {}) as Record<string, unknown>;
  const numOrNull = (value: unknown) => (typeof value === "number" && Number.isFinite(value) ? value : null);
  recordVehicleLog({
    profile, vehicleId, ts: snap.ts,
    lat: snap.lat, lng: snap.lng, soc: snap.soc, rangeKm: snap.range,
    actualRangeKm: snap.actualRange, mileage: snap.mileage,
    vehicleState: snap.vehicleState ?? null,
    chargeState: numOrNull(socStatus.charge_state),
    chargingPowerW: numOrNull(socStatus.charging_power),
    insideTemp: snap.insideTemp, outsideTemp: snap.outsideTemp,
    softwareVersion: typeof fotaStatus.current_version === "string" && fotaStatus.current_version
      ? fotaStatus.current_version : null,
  });
  try {
    syncEnergyFromPositions({ profile, vehicleId }, { from: Date.now() - 7 * 86400_000 });
  } catch (err) {
    console.warn("[energy-log] 车辆能源会话同步失败", err instanceof Error ? err.message : err);
  }
  writeMeta(true, undefined, null, slot);

  try {
    dispatchVehicleAlerts(normalized);
  } catch (err) {
    console.warn("[vehicle-alerts] 提醒评估失败", err instanceof Error ? err.message : err);
  }

  syncPublicData();

  appendFetchLog(
    "vehicle",
    "success",
    `采样 ${new Date(snap.ts).toLocaleString("zh-CN")} · 电量 ${snap.soc}% · 标准续航 ${snap.range}km · 实际 ${snap.actualRange}km · 里程 ${snap.mileage.toLocaleString()}km${extraNotes.length ? ` · ${extraNotes.join(" · ")}` : ""}`,
    vehicleSuccessDetail(normalized, snap, apiRequest),
  );
}

export async function runVehicleOnce(): Promise<void> {
  let payload: Record<string, unknown> | undefined;
  let apiRequest = null as ReturnType<typeof buildApiRequestDetail> | null;
  const dataFile = getVehicleFile();
  const vehicleId = activeSession()?.login?.vehicleId;
  let slot: "widget" | "status" = vehicleId ? "status" : "widget";

  try {
    if (
      activeSession() ||
      process.env.NIO_VEHICLE_API_URL ||
      process.env.NIO_API_URL ||
      process.env.NIO_VEHICLE_API_MODE === "widget" ||
      process.env.NIO_API_MODE === "widget" ||
      process.env.NIO_VEHICLE_ID ||
      process.env.NIO_ID ||
      process.env.NIO_VEHICLE_API_HEADERS ||
      process.env.NIO_API_HEADERS ||
      process.env.NIO_VEHICLE_ACCESS_TOKEN ||
      process.env.NIO_ACCESS_TOKEN
    ) {
      const apiConfig = loadFetchConfig();
      apiRequest = buildApiRequestDetail(apiConfig);
      console.log(`请求 ${apiConfig.method} 车辆状态`);
      if (apiConfig.body) {
        console.log(`Body: ${apiConfig.body.slice(0, 120)}${apiConfig.body.length > 120 ? "…" : ""}`);
      }
      try {
        payload = await fetchFromApi(apiConfig);
      } catch (error) {
        if (!vehicleId || !(error instanceof VehicleAccessError)) throw error;
        recordAuthSlot("status", false, error);
        appendFetchLog("vehicle", "info", `${error.message}，正在读取当前车辆的小组件车况`);
        slot = "widget";
        const widget = { url: widgetUrl(vehicleId), method: "GET", headers: {} };
        apiRequest = buildApiRequestDetail(widget);
        payload = await fetchFromApi(widget);
      }
    } else if (fs.existsSync(dataFile)) {
      payload = JSON.parse(fs.readFileSync(dataFile, "utf8"));
      apiRequest = buildApiRequestDetail({ method: "LOCAL", url: dataFile });
      console.log("未配置 API，跳过网络请求，仅刷新本地 vehicle.json");
    } else {
      throw new Error("请先登录蔚来账号或配置车辆 API");
    }

    await persistVehicle(payload!, slot, apiRequest);
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    const errorKind = extractErrorKind(err);
    recordAuthSlot(slot, false, err);
    appendFetchLog("vehicle", "error", `拉取失败：${message}`, vehicleErrorDetail(message, payload, apiRequest));
    writeMeta(false, message, errorKind);
    throw err;
  }
}

if (isDirectCliInvocation("fetch-vehicle.ts")) {
  const ROOT = path.resolve(getProjectRoot());
  loadEnv({ path: path.join(ROOT, "deploy", ".env") });
  loadEnv({ path: path.join(ROOT, ".env") });
  void runVehicleOnce().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
