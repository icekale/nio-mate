import { t } from "../../apps/web/i18n.js";
import { distanceKm } from "../../apps/web/modules/core.js";
import { mapCoordsFromGcj02 } from "./gcj02";
import { localFetch, workspaceKey } from "./local-api";

const CACHE_KEY = "nio_geocode_cache_v1" + (workspaceKey ?? "");
const MAX_ENTRIES = 200;
/** 约 100m 网格，减少重复请求 */
const GRID_SCALE = 1000;

interface CacheEntry {
  address: string;
  at: number;
}

function gridKey(lat: number, lng: number): string {
  return `${Math.round(lat * GRID_SCALE)}:${Math.round(lng * GRID_SCALE)}`;
}

function readCache(): Record<string, CacheEntry> {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    return raw ? (JSON.parse(raw) as Record<string, CacheEntry>) : {};
  } catch {
    return {};
  }
}

function writeCache(data: Record<string, CacheEntry>): void {
  const keys = Object.keys(data);
  if (keys.length > MAX_ENTRIES) {
    keys
      .sort((a, b) => data[a].at - data[b].at)
      .slice(0, keys.length - MAX_ENTRIES)
      .forEach((k) => delete data[k]);
  }
  try {
    localStorage.setItem(CACHE_KEY, JSON.stringify(data));
  } catch {
    /* quota */
  }
}

export function getCachedGeocode(lat: number, lng: number): string | null {
  const key = gridKey(lat, lng);
  return readCache()[key]?.address ?? null;
}

export function setCachedGeocode(lat: number, lng: number, address: string): void {
  const cache = readCache();
  cache[gridKey(lat, lng)] = { address, at: Date.now() };
  writeCache(cache);
}

/** 查询地名：填写了高德 Key 时用高德，否则用 OpenStreetMap；失败时抛出可直接显示的原因，地图上没有这里的地名时为 null。
 *  车停过的地方，地名由服务器和记录存在一起。lat/lng 为 GCJ-02 坐标 */
export async function lookUpAddress(lat: number, lng: number): Promise<string | null> {
  const res = await localFetch(`/api/geocode/reverse?lat=${lat}&lng=${lng}`);
  const body = (await res.json().catch(() => ({}))) as { address?: string; error?: string; message?: string };
  if (body.error === "no_name") return null;
  if (!res.ok || !body.address) throw new Error(body.message ?? t`地名查询失败，请稍后重试`);
  setCachedGeocode(lat, lng, body.address);
  return body.address;
}

const SAME_PLACE_KM = 0.15;

/**
 * 当前位置的名称，只用本机已有的围栏名和地名，不向地名服务发送位置：新的停车地点由后台按「地图 API」里的开关查询。
 * lat/lng 为蔚来 API 原始 GCJ-02 坐标；没有名称时返回 null，由页面显示坐标
 */
export async function knownPlaceName(lat: number, lng: number): Promise<string | null> {
  const here = mapCoordsFromGcj02(lat, lng);
  try {
    const res = await localFetch("/api/vehicle-states");
    const { states = [] } = (await res.json()) as { states?: Array<{ place: string | null; lat: number | null; lng: number | null }> };
    const near = states.reverse().find((state) => state.place && state.lat != null && state.lng != null
      && distanceKm(here.lat, here.lng, state.lat, state.lng) <= SAME_PLACE_KM);
    if (near) return near.place;
  } catch {
    /* 读不到记录时用查询过的地名 */
  }
  return getCachedGeocode(lat, lng);
}
