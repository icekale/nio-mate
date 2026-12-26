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

/** 查询地名：填写了高德 Key 时用高德，否则用 OpenStreetMap；失败时抛出可直接显示的原因。lat/lng 为 GCJ-02 坐标 */
export async function lookUpAddress(lat: number, lng: number): Promise<string> {
  const res = await localFetch(`/api/geocode/reverse?lat=${lat}&lng=${lng}`);
  const body = (await res.json().catch(() => ({}))) as { address?: string; message?: string };
  if (!res.ok || !body.address) throw new Error(body.message ?? "地名查询失败，请稍后重试");
  setCachedGeocode(lat, lng, body.address);
  return body.address;
}

/** lat/lng 为蔚来 API 原始 GCJ-02 坐标；查不到时返回 null，由页面显示坐标 */
export async function reverseGeocodeCached(lat: number, lng: number): Promise<string | null> {
  return getCachedGeocode(lat, lng) ?? lookUpAddress(lat, lng).catch(() => null);
}
