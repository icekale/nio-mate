import { localFetch, workspaceKey } from "./local-api";
import type { ChangeResponse } from "./change";
import {
  isDailyFile,
  isJourneyFile,
  type DailyFile,
  type DailyHistory,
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
    throw new Error(`${label} 返回空内容`);
  }

  if (trimmed.startsWith("<!") || trimmed.startsWith("<html") || trimmed.startsWith("<!DOCTYPE")) {
    throw new Error(
      `${label} 返回了 HTML 页面而非 JSON。` +
        (label.includes("API")
          ? " 请关闭「启用蔚来 API」，或检查 Token / URL 是否正确。"
          : " 请先登录蔚来账号，再点「刷新车况」。"),
    );
  }

  try {
    return JSON.parse(trimmed) as T;
  } catch {
    throw new Error(`${label} 不是合法 JSON`);
  }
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
    console.warn("[dashboard] 无法写入本地历史缓存:", err);
  }
}

export async function fetchVehicleData(): Promise<VehicleResponse | null> {
  const res = await localFetch(`/data/vehicle.json?_=${Date.now()}`);
  if (res.status === 404) return null;
  if (!res.ok) {
    // 502 只来自 Mac 版连接的服务器，回答里写明了原因
    const reason = res.status === 502 ? ((await res.json().catch(() => ({}))) as { error?: string }).error : "";
    throw new Error(reason || `无法读取车辆数据 (${res.status})`);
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

export async function loadFetchMeta(): Promise<FetchMeta | null> {
  try {
    const res = await localFetch(`/data/last-fetch.json?_=${Date.now()}`);
    if (!res.ok) return null;
    return readJsonResponse<FetchMeta>(res, "last-fetch.json");
  } catch {
    return null;
  }
}

export async function loadChangeFetchMeta(): Promise<FetchMeta | null> {
  try {
    const res = await localFetch(`/data/last-fetch-change.json?_=${Date.now()}`);
    if (!res.ok) return null;
    return readJsonResponse<FetchMeta>(res, "last-fetch-change.json");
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
    return readJsonResponse<FetchMeta>(res, "last-fetch-checkin.json");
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

export async function fetchDailyHistory(): Promise<DailyHistory> {
  try {
    const res = await localFetch(`/data/daily-history.json?_=${Date.now()}`);
    if (!res.ok) return {};
    const raw = await readJsonResponse<unknown>(res, "daily-history.json");
    return raw && typeof raw === "object" && !Array.isArray(raw) ? (raw as DailyHistory) : {};
  } catch {
    return {};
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

export async function fetchChangeData(): Promise<ChangeResponse | null> {
  try {
    const res = await localFetch(`/data/change.json?_=${Date.now()}`);
    if (!res.ok) return null;
    return readJsonResponse<ChangeResponse>(res, "change.json");
  } catch (err) {
    console.warn("[dashboard] 无法读取换电记录", err);
    return null;
  }
}

export type FetchTarget = "vehicle" | "change" | "checkin" | "all";

async function triggerServerFetchTarget(target: FetchTarget): Promise<void> {
  const path =
    target === "vehicle"
      ? "/api/fetch-vehicle"
      : target === "change"
        ? "/api/fetch-change"
        : target === "checkin"
          ? "/api/fetch-checkin"
          : "/api/fetch-now";
  const label =
    target === "vehicle" ? "车辆" : target === "change" ? "换电" : target === "checkin" ? "签到" : "全部";

  let res: Response;
  try {
    res = await localFetch(path, {
      method: "POST",
      headers: target === "checkin" ? { "X-NIO-Checkin": "submit" } : undefined,
    });
  } catch {
    throw new Error(
      `无法连接拉取服务（${path}）。本地开发请另开终端运行 npm run serve:api；NAS 请确认 nio-fetcher 容器在运行。`,
    );
  }
  if (!res.ok) {
    let detail = "";
    try {
      const body = (await res.json()) as { error?: string };
      if (body.error) detail = `: ${body.error}`;
    } catch {
      /* ignore */
    }
    throw new Error(`触发${label}拉取失败 (${res.status})${detail}`);
  }
}

export async function triggerServerFetchVehicle(): Promise<void> {
  return triggerServerFetchTarget("vehicle");
}

export async function triggerServerFetchChange(): Promise<void> {
  return triggerServerFetchTarget("change");
}

export async function triggerServerFetchCheckin(): Promise<void> {
  return triggerServerFetchTarget("checkin");
}

export async function triggerServerFetch(): Promise<void> {
  return triggerServerFetchTarget("all");
}
