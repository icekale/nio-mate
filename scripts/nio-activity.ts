import { loadCheckinFetchConfig } from "./nio-checkin.js";
import { fetchWithAsciiHeaders } from "./http-headers.js";

/**
 * 活动签到：接口是 POST /n/a/csd-activity/checkin，参数名是 activity_collection_id，
 * 取值是场次的 activity_id（不是活动集合 id）。H5 不调用它，只有 App 扫码签到会走。
 * 报名（/n/a/csd-activity/participation）需要选场次、票种并填写报名表单，可能占名额或付费，不做自动化。
 */
const GATEWAY = "https://gateway-front-external.nio.com/moat/10086";
/** 活动列表在 2001244 应用下。 */
const FEED_GATEWAY = "https://gateway-front-external.nio.com/moat/2001244";
const FEED_PATH = "/n/a/csd-activity/collection/list";

export interface ActivityScene {
  id: string;
  name: string;
  startAt: number | null;
  endAt: number | null;
}

export interface ActivityRegistration {
  registered: boolean;
  /** 只有线上活动才自动签到；线下打卡需要到场。 */
  online: boolean;
  title: string | null;
  checkInStartAt: number | null;
  checkInEndAt: number | null;
  scenes: ActivityScene[];
}

export interface ActivityCheckIn {
  ok: boolean;
  credit: number;
  error: string | null;
}

export interface ActivityFeedItem {
  id: string;
  title: string;
  online: boolean;
}

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

function array(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : typeof value === "number" ? String(value) : "";
}

function number(value: unknown): number | null {
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function seconds(value: unknown): number | null {
  const n = number(value);
  return n === null || n <= 0 ? null : n * 1000;
}

function resultCode(raw: Record<string, unknown>): string {
  return text(raw.result_code ?? raw.resultCode).toLowerCase();
}

function resultMessage(raw: Record<string, unknown>, fallback: string): string {
  return text(raw.display_msg ?? raw.message ?? raw.debug_msg) || fallback;
}

function bool(value: unknown): boolean {
  return value === true || value === 1 || value === "1" || value === "true";
}

async function request(path: string, method: "GET" | "POST", body?: string, gateway = GATEWAY): Promise<Record<string, unknown>> {
  const config = loadCheckinFetchConfig();
  if (!config) throw new Error("请先登录蔚来账号或配置签到 Token");
  const headers: Record<string, string> = { ...config.headers, Accept: "application/json" };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetchWithAsciiHeaders(gateway + path, {
    method,
    headers,
    body,
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  if (!response.ok) throw new Error(`活动接口 HTTP ${response.status}`);
  const raw = await response.json().catch(() => null);
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw new Error("活动接口返回格式异常");
  return raw as Record<string, unknown>;
}

export function parseActivityScenes(raw: unknown): ActivityScene[] {
  return array(record(raw).activity_list)
    .map((item) => record(item))
    .filter((item) => text(item.activity_id))
    .map((item) => ({
      id: text(item.activity_id),
      name: text(item.activity_name),
      startAt: seconds(item.start_time),
      endAt: seconds(item.end_time),
    }));
}

/** 是否已报名看 my_detail；场次列表看 participation/detail；线上标记和签到时间看 collection/detail。 */
export async function fetchActivityRegistration(collectionId: string): Promise<ActivityRegistration> {
  const query = `activity_collection_id=${encodeURIComponent(collectionId)}`;
  const mine = await request(`/n/a/csd-activity/collection/my_detail?${query}&channel_source=10086`, "GET");
  const registered = resultCode(mine) === "success" && Object.keys(record(mine.data)).length > 0;
  const detail = await request(`/n/a/csd-activity/collection/participation/detail?${query}`, "GET");
  const data = record(detail.data);
  const collection = record((await request(`/n/a/csd-activity/collection/detail?${query}`, "GET")).data);
  return {
    registered,
    online: collection.online === true,
    title: text(data.title) || text(collection.title) || null,
    checkInStartAt: seconds(collection.checkin_start_time),
    checkInEndAt: seconds(collection.checkin_end_time),
    scenes: parseActivityScenes(data),
  };
}

export async function checkInActivity(sceneId: string): Promise<ActivityCheckIn> {
  const raw = await request(`/n/a/csd-activity/checkin?activity_collection_id=${encodeURIComponent(sceneId)}`, "POST", "{}");
  if (resultCode(raw) !== "success") return { ok: false, credit: 0, error: resultMessage(raw, "签到失败") };
  const data = record(raw.data);
  if (data.action_result !== true) {
    return { ok: false, credit: 0, error: text(data.result_code) || "未报名或不在签到时间" };
  }
  return { ok: true, credit: Math.max(0, Math.trunc(number(data.checkin_credit) ?? 0)), error: null };
}

export function parseActivityFeed(raw: unknown): ActivityFeedItem[] {
  return array(record(record(raw).data).blocks)
    .map((item) => record(record(item).detail))
    .filter((detail) => text(detail.activity_collection_id))
    .map((detail) => ({
      id: text(detail.activity_collection_id),
      title: text(detail.title),
      online: detail.online === true,
    }));
}

/** 没有配置 NIO_ACTIVITY_IDS 时，从活动列表里自动找线上活动（online=true）。 */
export async function fetchOnlineActivityIds(maxPages = 3): Promise<string[]> {
  const ids: string[] = [];
  let lastId = "";
  for (let page = 0; page < maxPages; page++) {
    const raw = await request(`${FEED_PATH}${lastId ? `?last_id=${encodeURIComponent(lastId)}` : ""}`, "GET", undefined, FEED_GATEWAY);
    const data = record(raw.data);
    for (const item of parseActivityFeed(raw)) {
      if (item.online && !ids.includes(item.id)) ids.push(item.id);
    }
    lastId = text(data.last_id);
    if (!bool(data.has_more) || !lastId) break;
  }
  return ids;
}
