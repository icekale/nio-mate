import { fromServer, t } from "../../apps/web/i18n.js";
import { localFetch, ofCar, workspaceKey, rewardsNamed } from "./local-api";
import type { ChangeResponse } from "./change";
import {
  isDailyFile,
  isJourneyFile,
  type DailyFile,
  type JourneyFile,
  type JourneyHistoryItem,
} from "./trip";
import { isPowerFile, type PowerFile } from "./power";
import { localDayKey } from "./date-utils";
import type { CheckinData } from "./checkin";
import { normalizeCheckinData } from "./checkin";
import type { VehicleResponse, VehicleSnapshot } from "./vehicle";
import { extractVehicleStatus, isUsableVehicleResponse, normalizeVehicleResponse, parseSnapshotHistory } from "./vehicle";

const HISTORY_KEY = "nio_vehicle_history_v1";

export interface FetchMeta {
  ok: boolean;
  at: number;
  error: string | null;
  errorKind?: "sign" | "auth" | "generic" | null;
}

async function readJsonResponse<T>(res: Response, label: string): Promise<T> {
  const text = await res.text();
  const trimmed = text.trim();

  if (!trimmed) {
    throw new Error(t`${label} 返回空内容`);
  }

  if (trimmed.startsWith("<!") || trimmed.startsWith("<html") || trimmed.startsWith("<!DOCTYPE")) {
    throw new Error(
      t`${label} 返回了 HTML 页面而非 JSON。${(label.includes("API")
          ? t` 请关闭「启用蔚来 API」，或检查 Token / URL 是否正确。`
          : t` 请先登录蔚来账号，再点「刷新车况」。`)}`,
    );
  }

  try {
    return JSON.parse(trimmed) as T;
  } catch {
    throw new Error(t`${label} 不是合法 JSON`);
  }
}

/** 上次读取的结果。失败的原因是服务写的中文，这里没有经过 response.json()，要自己换成英文 */
async function readMeta(res: Response, label: string): Promise<FetchMeta> {
  const meta = await readJsonResponse<FetchMeta>(res, label);
  return meta.error ? { ...meta, error: fromServer(meta.error) } : meta;
}

export function loadHistory(): VehicleSnapshot[] {
  if (window.nioAccount || workspaceKey) return [];
  try {
    const raw = localStorage.getItem(HISTORY_KEY);
    return raw ? JSON.parse(raw) : [];
  } catch {
    return [];
  }
}

export function saveHistory(history: VehicleSnapshot[]): void {
  if (window.nioAccount || workspaceKey) return;
  try {
    localStorage.setItem(HISTORY_KEY, JSON.stringify(history));
  } catch (err) {
    console.warn(t`[dashboard] 无法写入本地历史缓存:`, err);
  }
}


export async function fetchVehicleData(car?: string): Promise<VehicleResponse | null> {
  const res = await localFetch(`/data/vehicle.json?_=${Date.now()}`, ofCar(car));
  if (res.status === 404) return null;
  if (!res.ok) {
    // 502 只来自 Mac 版连接的服务器，回答里写明了原因
    const reason = res.status === 502 ? ((await res.json().catch(() => ({}))) as { error?: string }).error : "";
    throw new Error(reason || t`无法读取车辆数据 (${res.status})`);
  }
  return normalizeVehicleResponse(await readJsonResponse<VehicleResponse>(res, "vehicle.json"));
}

export async function peekVehicleSignals(): Promise<{
  vehicleState: number | null;
  fotaStatus: number | null;
} | null> {
  try {
    const res = await localFetch(`/data/vehicle.json?_=${Date.now()}`);
    if (!res.ok) return null;
    const payload = normalizeVehicleResponse(await readJsonResponse<VehicleResponse>(res, "vehicle.json"));
    if (!isUsableVehicleResponse(payload)) return null;
    const status = extractVehicleStatus(payload);
    return {
      vehicleState: status?.exterior_status.vehicle_state ?? null,
      fotaStatus: status?.fota_status?.fota_status ?? null,
    };
  } catch {
    return null;
  }
}

export async function fetchServerHistory(): Promise<VehicleSnapshot[] | null> {
  try {
    const res = await localFetch(`/data/history.json?_=${Date.now()}`);
    if (!res.ok) return null;
    const raw = await readJsonResponse<unknown>(res, "history.json");
    return parseSnapshotHistory(raw);
  } catch {
    return null;
  }
}

export async function loadFetchMeta(car?: string): Promise<FetchMeta | null> {
  try {
    const res = await localFetch(`/data/last-fetch.json?_=${Date.now()}`, ofCar(car));
    if (!res.ok) return null;
    return await readMeta(res, "last-fetch.json");
  } catch {
    return null;
  }
}

export async function loadChangeFetchMeta(car?: string): Promise<FetchMeta | null> {
  try {
    const res = await localFetch(`/data/last-fetch-change.json?_=${Date.now()}`, ofCar(car));
    if (!res.ok) return null;
    return await readMeta(res, "last-fetch-change.json");
  } catch {
    return null;
  }
}

export async function fetchCheckinData(): Promise<CheckinData | null> {
  try {
    const res = await localFetch(`/data/checkin.json?_=${Date.now()}`);
    if (res.ok) {
      const raw = await readJsonResponse<unknown>(res, "checkin.json");
      const normalized = normalizeCheckinData(raw);
      if (normalized?.run_day) return normalized.run_day === localDayKey() ? normalized : null;
      if (normalized) {
        const meta = await loadCheckinFetchMeta();
        return meta?.ok && localDayKey(meta.at) === localDayKey() ? normalized : null;
      }
    }

    // 车况里的签到状态属于车辆的账号
    if (rewardsNamed()) return null;
    const meta = await loadFetchMeta();
    if (!meta?.ok || localDayKey(meta.at) !== localDayKey()) return null;
    const vehicleRes = await localFetch(`/data/vehicle.json?_=${Date.now()}`);
    if (!vehicleRes.ok) return null;
    const vehicleRaw = await readJsonResponse<unknown>(vehicleRes, "vehicle.json");
    return normalizeCheckinData(vehicleRaw);
  } catch {
    return null;
  }
}

export async function loadCheckinFetchMeta(): Promise<FetchMeta | null> {
  try {
    const res = await localFetch(`/data/last-fetch-checkin.json?_=${Date.now()}`);
    if (!res.ok) return null;
    return await readMeta(res, "last-fetch-checkin.json");
  } catch {
    return null;
  }
}

export async function fetchJourneyData(): Promise<JourneyFile | null> {
  try {
    const res = await localFetch(`/data/journey.json?_=${Date.now()}`);
    if (!res.ok) return null;
    const raw = await readJsonResponse<unknown>(res, "journey.json");
    return isJourneyFile(raw) ? raw : null;
  } catch {
    return null;
  }
}

export async function fetchDailyData(): Promise<DailyFile | null> {
  try {
    const res = await localFetch(`/data/daily.json?_=${Date.now()}`);
    if (!res.ok) return null;
    const raw = await readJsonResponse<unknown>(res, "daily.json");
    return isDailyFile(raw) ? raw : null;
  } catch {
    return null;
  }
}

export async function fetchJourneyHistory(): Promise<JourneyHistoryItem[]> {
  try {
    const res = await localFetch(`/data/journey-history.json?_=${Date.now()}`);
    if (!res.ok) return [];
    const raw = await readJsonResponse<unknown>(res, "journey-history.json");
    return Array.isArray(raw) ? (raw as JourneyHistoryItem[]) : [];
  } catch {
    return [];
  }
}

export async function fetchPowerData(): Promise<PowerFile | null> {
  try {
    const res = await localFetch(`/data/power.json?_=${Date.now()}`);
    if (!res.ok) return null;
    const raw = await readJsonResponse<unknown>(res, "power.json");
    return isPowerFile(raw) ? raw : null;
  } catch {
    return null;
  }
}

/** 还没有订单时为 null；读不到时报错，不然页面会当作没有 */
export async function fetchChangeData(car?: string): Promise<ChangeResponse | null> {
  const res = await localFetch(`/data/change.json?_=${Date.now()}`, ofCar(car));
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(t`无法读取服务订单 (${res.status})`);
  return readJsonResponse<ChangeResponse>(res, "change.json");
}

export type FetchTarget = "vehicle" | "change" | "checkin" | "all";

async function triggerServerFetchTarget(target: FetchTarget, car?: string): Promise<void> {
  const path =
    target === "vehicle"
      ? "/api/fetch-vehicle"
      : target === "change"
        ? "/api/fetch-change"
        : target === "checkin"
          ? "/api/fetch-checkin"
          : "/api/fetch-now";
  const label =
    target === "vehicle" ? t`车辆` : target === "change" ? t`换电` : target === "checkin" ? t`签到` : t`全部`;

  const res = await localFetch(path, {
    method: "POST",
    headers: target === "checkin" ? { "X-NIO-Checkin": "submit" } : ofCar(car)?.headers,
  });
  if (res.status === 401) throw new Error(t`登录已失效，请重新登录`);
  if (!res.ok) {
    let detail = "";
    try {
      const body = (await res.json()) as { error?: string };
      if (body.error) detail = `: ${body.error}`;
    } catch {
      /* ignore */
    }
    throw new Error(t`读取${label}失败 (${res.status})${detail}`);
  }
}

export async function triggerServerFetchVehicle(): Promise<void> {
  return triggerServerFetchTarget("vehicle");
}

export async function triggerServerFetchChange(car?: string): Promise<void> {
  return triggerServerFetchTarget("change", car);
}

export async function triggerServerFetchCheckin(): Promise<void> {
  return triggerServerFetchTarget("checkin");
}

export async function triggerServerFetch(): Promise<void> {
  return triggerServerFetchTarget("all");
}
