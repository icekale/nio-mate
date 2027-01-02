import { t } from "../../apps/web/i18n.js";
import { consumption, distanceKm, drivenKm } from "../../apps/web/modules/core.js";
import type { SwapStation } from "./swap-archive";
import type { DriveRecord } from "./timeline";

/** 坐标都是 GCJ-02，与底图一致，不用再换算 */
export interface MapPoint { lat: number; lng: number }

export type StationKind = "swap" | "nio" | "other";
export const STATION_KINDS: Record<StationKind, { label: string; color: string }> = {
  swap: { label: t`换电站`, color: "#b45309" },
  nio: { label: t`蔚来充电站`, color: "#00a3a3" },
  other: { label: t`其他品牌`, color: "#64748b" },
};

export interface MapStation extends MapPoint {
  /** 临时编号，只能用来读这座站的详情 */
  id: string;
  name: string;
  kind: StationKind;
  /** 离查找位置的直线距离 */
  km: number;
  /** 现在不能用的原因，例如“休息中”“维护中” */
  closed: string | null;
  hours: string | null;
  tags: string[];
}
export interface StationDetail { /** 固定编号，用来读现在的电池 */ number: string | null; address: string | null }
export interface FoundPlace extends MapPoint { name: string; address: string | null }

export interface PlanStop extends MapPoint {
  id: string | null;
  name: string;
  /** 起点和终点为 null */
  kind: "swap" | "charge" | null;
  note: string | null;
  next: string | null;
}
export interface RoutePlan {
  label: string | null;
  km: number | null;
  minutes: number | null;
  refillMinutes: number | null;
  refills: number;
  toll: string | null;
  risk: boolean;
  stops: PlanStop[];
  line: Array<[number, number]>;
}

/** 其他品牌的站太多，只在这个范围内查 */
export const OTHERS_KM = 5;
const FARTHEST_KM = 30;

/** 地图上看得见的范围有多大，就查多大 */
export function searchKm(corner: number, others: boolean): number {
  return Math.round(Math.min(others ? OTHERS_KM : FARTHEST_KM, Math.max(1, corner)) * 10) / 10;
}

/** 地图移开了多少才值得再查一次：中心移出一半，或看的范围大了一半 */
export function movedAway(searched: MapPoint & { km: number }, center: MapPoint, corner: number, others: boolean): boolean {
  const shift = distanceKm(searched.lat, searched.lng, center.lat, center.lng);
  return shift > searched.km / 2 || searchKm(corner, others) > searched.km * 1.5;
}

/** 与后台的 station_key 一致：括号里的提示、品牌和标点不算站名，服务区的方向写在前面或后面都算同一座 */
export function stationKey(name: string): string {
  const text = name.replace(/（已停运）|【[^】]*】|\[[^\]]*\]/g, "").replace(/换电站/g, "").replace(/蔚来/g, "").replace(/[^\p{L}\p{N}]/gu, "");
  return text.replace(/^(.*服务区)(.*方向)$/, "$2$1");
}

/** 去过几次，按站名对；旧记录里的站名写法可能不同 */
export function visitCounts(stations: Array<Pick<SwapStation, "name" | "count">>): Map<string, number> {
  const counts = new Map<string, number>();
  for (const { name, count } of stations) counts.set(stationKey(name), (counts.get(stationKey(name)) ?? 0) + count);
  return counts;
}

const ASKED = "nio-station";
/** 换电档案和加电地图互相点过去时要看的那座站；换页会重新载入，所以记在这个标签页里。有位置的带上，用 GCJ-02 */
export interface AskedStation { name: string; at?: MapPoint }
export function askStation(station: AskedStation): void {
  try { sessionStorage.setItem(ASKED, JSON.stringify(station)); } catch { /* 照样打开，只是没有选中 */ }
}
/** 取走后就没有了，以后再打开不受影响 */
export function takeStation(): AskedStation | null {
  try {
    const asked = JSON.parse(sessionStorage.getItem(ASKED) ?? "null") as AskedStation | null;
    sessionStorage.removeItem(ASKED);
    return asked;
  } catch { return null; }
}

export function shownStations(stations: MapStation[], kinds: ReadonlySet<StationKind>, openOnly: boolean): MapStation[] {
  return stations.filter(station => kinds.has(station.kind) && !(openOnly && station.closed));
}

/** 在同一个地方才算“旁边”；公开地图的位置只精确到约 100 米 */
const BESIDE_KM = 0.3;
/** 高速服务区在哪个方向，两种写法：“上海方向G42…服务区”和“G15…服务区海口方向” */
function roadSide(name: string): string | null {
  const text = name.replace(/【[^】]*】|\s/g, "");
  return (/^([^方]{1,6})方向/.exec(text) ?? /服务区([^方]{1,6})方向/.exec(text))?.[1] ?? null;
}

/** 充电站旁边最近的换电站。服务区对面方向的不算，开车过不去 */
export function swapBeside(station: MapStation, stations: MapStation[]): MapStation | null {
  if (station.kind === "swap") return null;
  const side = roadSide(station.name);
  const near = stations.flatMap(swap => {
    const km = distanceKm(station.lat, station.lng, swap.lat, swap.lng), other = roadSide(swap.name);
    return swap.kind !== "swap" || km > BESIDE_KM || (side && other && side !== other) ? [] : [{ swap, km }];
  });
  return near.sort((a, b) => a.km - b.km)[0]?.swap ?? null;
}

const LONG_KM = 30;
/** 规划长途用的电耗：有 3 次以上 30 公里以上的行程就只看这些，按里程加权；没有合适的行程时为 null */
export function usualConsumption(drives: DriveRecord[]): number | null {
  const rows = drives.flatMap(drive => {
    const per100 = consumption(drive), km = drivenKm(drive);
    return per100 === null || drive.tripId || per100 < 5 || per100 > 60 ? [] : [{ per100, km }];
  });
  const long = rows.filter(row => row.km >= LONG_KM);
  const used = long.length >= 3 ? long : rows;
  const km = used.reduce((sum, row) => sum + row.km, 0);
  return km > 0 ? Math.round(used.reduce((sum, row) => sum + row.per100 * row.km, 0) / km * 10) / 10 : null;
}

export interface CarBattery { settings?: { usableKwh?: number | null; capacityChanges?: Array<{ from: string; usableKwh: number }> }; measuredKwh?: number | null }
/** 现在这块电池多少度：与「车辆与电池」一致，先用蔚来读到的，没有时用车主填的 */
export function batteryKwh({ settings, measuredKwh }: CarBattery, today: string): number | null {
  const latest = (settings?.capacityChanges ?? []).filter(change => change.from <= today).sort((a, b) => a.from.localeCompare(b.from)).at(-1);
  const kwh = measuredKwh ?? latest?.usableKwh ?? settings?.usableKwh ?? null;
  return kwh === null ? null : Math.round(kwh * 10) / 10;
}

/** 电池的标称度数。蔚来只认这些：填实际能用的 73 度，路线上就全是充电，不安排换电 */
export const PACKS = [42, 60, 70, 75, 85, 100, 102, 150];
/** 实际能用的比标称的少，取刚好装得下的那一种 */
export const packOf = (usable: number | null) => usable === null ? null : PACKS.find(pack => pack >= usable - 0.5) ?? null;
/** 按标称度数规划会高估续航，把电耗按同样的比例调高，算出来的续航才和实际一样 */
export function planConsumption(per100: number, pack: number, usable: number | null): number {
  const scale = usable !== null && packOf(usable) === pack ? Math.max(1, pack / usable) : 1;
  return Math.min(60, Math.round(per100 * scale * 10) / 10);
}

export function minutesText(minutes: number): string {
  const whole = Math.round(minutes), hours = Math.floor(whole / 60), rest = whole % 60;
  return [hours && t`${hours} 小时`, (rest || !hours) && t`${rest} 分钟`].filter(Boolean).join(" ");
}

export const kmText = (km: number) => km < 1 ? t`${Math.round(km * 1000)} 米` : `${km < 100 ? km.toFixed(1) : Math.round(km)} km`;
