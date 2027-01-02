/** 读服务器存在 /data 下的文件，和让它马上去蔚来读一次 */
import { fromServer, t } from "../../apps/web/i18n.js";
import type { ChangeResponse } from "./change";
import { normalizeCheckinData, type CheckinData } from "./checkin";
import { localDayKey } from "./date-utils";
import { localFetch, ofCar, rewardsNamed, workspaceKey } from "./local-api";
import type { NioErrorKind } from "./nio-api-errors";
import { isPowerFile, type PowerFile } from "./power";
import { isDailyFile, isJourneyFile, type DailyFile, type JourneyFile, type JourneyHistoryItem } from "./trip";
import { extractVehicleStatus, normalizeVehicleResponse, parseSnapshotHistory, type VehicleResponse, type VehicleSnapshot } from "./vehicle";

/** 上次读取的结果 */
export interface FetchMeta {
  ok: boolean;
  at: number;
  error: string | null;
  errorKind?: NioErrorKind | null;
}

/** 每次都要新的，不用浏览器存着的 */
const dataFile = (name: string, car?: string) => localFetch(`/data/${name}.json?_=${Date.now()}`, ofCar(car));

async function contentOf<T>(response: Response, name: string): Promise<T> {
  const label = `${name}.json`, text = (await response.text()).trim();
  if (!text) throw new Error(t`${label} 返回空内容`);
  // 没有登录时，服务器对所有地址都回登录页
  if (/^<(!|html)/.test(text)) throw new Error(t`${label} 返回了 HTML 页面而非 JSON。${t` 请先登录蔚来账号，再点「刷新车况」。`}`);
  try {
    return JSON.parse(text) as T;
  } catch {
    throw new Error(t`${label} 不是合法 JSON`);
  }
}

/** 可有可无的文件：没有、读不到、内容不对都当作没有，为 null */
async function optional<T>(name: string, pick: (content: unknown) => T | null, car?: string): Promise<T | null> {
  try {
    const response = await dataFile(name, car);
    return response.ok ? pick(await contentOf(response, name)) : null;
  } catch {
    return null;
  }
}
const only = <T>(known: (content: unknown) => content is T) => (content: unknown) => known(content) ? content : null;

/* ---------- 车况 ---------- */

/** 还没有读到过时为 null */
export async function fetchVehicleData(car?: string): Promise<VehicleResponse | null> {
  const response = await dataFile("vehicle", car);
  if (response.status === 404) return null;
  if (!response.ok) {
    // 502 只来自 Mac 版连接的服务器，回答里写明了原因
    const { error } = (response.status === 502 ? await response.json().catch(() => null) : null) as { error?: string } | null ?? {};
    throw new Error(error || t`无法读取车辆数据 (${response.status})`);
  }
  return normalizeVehicleResponse(await contentOf(response, "vehicle"));
}

/** 只看车在不在开、有没有在装新软件，用来决定隔多久再读 */
export const peekVehicleSignals = () => optional("vehicle", content => {
  const status = extractVehicleStatus(content);
  return status && { vehicleState: status.exterior_status.vehicle_state, fotaStatus: status.fota_status.fota_status };
});

export const fetchServerHistory = () => optional("history", parseSnapshotHistory);

/** 服务器没有 history.json 时，采样记在浏览器里。按车打开的页面不用：浏览器里分不清是哪辆 */
const HISTORY = "nio_vehicle_history_v1";
const ownHistory = () => !window.nioAccount && !workspaceKey;

export function loadHistory(): VehicleSnapshot[] {
  try {
    return (ownHistory() && parseSnapshotHistory(JSON.parse(localStorage.getItem(HISTORY) ?? "[]"))) || [];
  } catch {
    return [];
  }
}

export function saveHistory(history: VehicleSnapshot[]): void {
  if (!ownHistory()) return;
  try {
    localStorage.setItem(HISTORY, JSON.stringify(history));
  } catch (err) {
    console.warn(t`[dashboard] 无法写入本地历史缓存:`, err);
  }
}

/* ---------- 上次读取的结果 ---------- */

/** 失败的原因是服务器写的中文。这里没有经过 response.json()，要自己换成英文 */
const metaFile = (name: string) => (car?: string) => optional(name, content => {
  const meta = content as FetchMeta;
  return meta.error ? { ...meta, error: fromServer(meta.error) } : meta;
}, car);
export const loadFetchMeta = metaFile("last-fetch");
export const loadChangeFetchMeta = metaFile("last-fetch-change");
const checkinMeta = metaFile("last-fetch-checkin");
export const loadCheckinFetchMeta = () => checkinMeta();

/* ---------- 签到、行程、家充桩、订单 ---------- */

/** 今天的签到状态；没有今天的就是 null，不拿昨天的充数 */
export async function fetchCheckinData(): Promise<CheckinData | null> {
  const today = localDayKey();
  const readToday = async (meta: Promise<FetchMeta | null>) => { const last = await meta; return last?.ok && localDayKey(last.at) === today; };

  const own = await optional("checkin", normalizeCheckinData);
  // 旧版没有写是哪天的，看上次读取的时间
  if (own) return (own.run_day ? own.run_day === today : await readToday(loadCheckinFetchMeta())) ? own : null;
  // 车况里的签到状态属于车辆的账号
  if (rewardsNamed() || !await readToday(loadFetchMeta())) return null;
  return optional("vehicle", normalizeCheckinData);
}

export const fetchJourneyData = () => optional<JourneyFile>("journey", only(isJourneyFile));
export const fetchDailyData = () => optional<DailyFile>("daily", only(isDailyFile));
export const fetchPowerData = () => optional<PowerFile>("power", only(isPowerFile));
export const fetchJourneyHistory = async () =>
  await optional<JourneyHistoryItem[]>("journey-history", only((content): content is JourneyHistoryItem[] => Array.isArray(content))) ?? [];

/** 还没有订单时为 null；读不到时报错，不然页面会当作没有 */
export async function fetchChangeData(car?: string): Promise<ChangeResponse | null> {
  const response = await dataFile("change", car);
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(t`无法读取服务订单 (${response.status})`);
  return contentOf(response, "change");
}

/* ---------- 马上读一次 ---------- */

async function readNow(what: string, name: string, headers?: HeadersInit): Promise<void> {
  const response = await localFetch(`/api/fetch-${what}`, { method: "POST", headers });
  if (response.ok) return;
  if (response.status === 401) throw new Error(t`登录已失效，请重新登录`);
  const { error } = await response.json().catch(() => null) as { error?: string } | null ?? {};
  throw new Error(t`读取${name}失败 (${response.status})${error ? `: ${error}` : ""}`);
}
export const triggerServerFetch = () => readNow("now", t`全部`);
export const triggerServerFetchVehicle = () => readNow("vehicle", t`车辆`);
export const triggerServerFetchChange = (car?: string) => readNow("change", t`换电`, ofCar(car)?.headers);
/** 这一个会真的签到，要写明是用户点的 */
export const triggerServerFetchCheckin = () => readNow("checkin", t`签到`, { "X-NIO-Checkin": "submit" });
