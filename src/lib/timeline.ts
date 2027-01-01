import { t } from "../../apps/web/i18n.js";
import { localFetch } from "./local-api";
import type { VehicleStatistics } from "./statistics";

export type TimelineKind = "drive" | "charge" | "swap" | "parked";
export type TimelineFilter = "all" | TimelineKind;

export interface DriveRecord {
  id: string;
  startAt: number;
  endAt: number;
  startLat: number | null;
  startLng: number | null;
  endLat: number | null;
  endLng: number | null;
  distanceKm: number;
  durationMin: number;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  startMileage: number | null;
  endMileage: number | null;
  avgSpeedKmh: number | null;
  maxSpeedKmh: number | null;
  energyKwh: number | null;
  outsideTempAvg: number | null;
  insideTempAvg: number | null;
  startPlace?: string | null;
  endPlace?: string | null;
  startAddress?: string | null;
  endAddress?: string | null;
  /** 本应用没有记录到、来自蔚来的行程；路线还没有读到时没有地点 */
  fromNio?: boolean;
  /** 在蔚来 APP 里合并过的行程的每一段，旧的在前；旧版服务器没有 */
  legs?: DriveLeg[];
  /** 每一段取自蔚来的「原旅程」，还是按中途停车分的；后一种连里程也是按轨迹分摊的 */
  legsFrom?: "originals" | "stops";
  /** 合并行程的其中一段：整条行程的编号，用来读轨迹。耗电是按轨迹分摊的 */
  tripId?: string;
}

export type DriveLeg = Pick<DriveRecord, "startAt" | "endAt" | "distanceKm" | "durationMin" | "energyKwh" | "startMileage" | "endMileage"
  | "startLat" | "startLng" | "endLat" | "endLng" | "startPlace" | "endPlace" | "startAddress" | "endAddress">;

export interface EnergySessionRecord {
  id: string;
  kind: "charge" | "swap";
  source: string;
  startAt: number;
  endAt: number | null;
  durationMin: number | null;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  startMileage: number | null;
  endMileage: number | null;
  energyKwh: number | null;
  energySource: string;
  maxPowerW: number | null;
  stationName: string | null;
  address: string | null;
  lat: number | null;
  lng: number | null;
  geofenceName: string | null;
  orderNo: string | null;
  orderCost: number | null;
  cost: number | null;
  costSource: string;
  currency: string;
  notes: string | null;
  confidence: string;
}

export interface VehicleStateRecord {
  id: string;
  state: string;
  startAt: number;
  endAt: number | null;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  lat: number | null;
  lng: number | null;
  /** 围栏名称，没有围栏时为查询到的地名 */
  place: string | null;
  /** 停放期间里程增加，说明中间漏记了行驶 */
  moved: boolean;
  /** null 表示没有记录 */
  guarded: boolean | null;
}

export interface TimelineItem {
  key: string;
  kind: TimelineKind;
  id: string;
  startAt: number;
  endAt: number | null;
  durationMin: number | null;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  distanceKm: number | null;
  energyKwh: number | null;
  maxPowerW: number | null;
  avgSpeedKmh: number | null;
  maxSpeedKmh: number | null;
  title: string;
  subtitle: string | null;
  cost: number | null;
  currency: string;
  orderNo: string | null;
  address: string | null;
  latitude: number | null;
  longitude: number | null;
  drive: DriveRecord | null;
  session: EnergySessionRecord | null;
  parked: VehicleStateRecord | null;
}

interface ApiPayload<T> {
  ok?: boolean;
  error?: string;
  drives?: T[];
  sessions?: T[];
  states?: T[];
}

async function apiList<T>(path: string, key: "drives" | "sessions" | "states"): Promise<T[]> {
  const res = await localFetch(path);
  if (!res.ok) throw new Error(t`无法读取记录 (${res.status})`);
  const body = (await res.json()) as ApiPayload<T>;
  if (body.ok === false) throw new Error(body.error || t`读取记录失败`);
  return (body[key] as T[] | undefined) ?? [];
}

/** 最近的行程，从新到旧；读不到时为空 */
export async function fetchRecentDrives(limit: number): Promise<DriveRecord[]> {
  return apiList<DriveRecord>(`/api/drives?limit=${limit}`, "drives").catch(() => []);
}

/** 合并过的行程换成其中的每一段，从新到旧。蔚来只给整条的电量，中途的不知道 */
export function legsOf(drives: DriveRecord[]): DriveRecord[] {
  return drives.flatMap(({ legs, ...drive }) => !legs?.length ? [drive] : legs.map((leg, i) => ({
    ...drive, startPlace: null, startAddress: null, endPlace: null, endAddress: null, ...leg, id: `${drive.id}:${i}`, tripId: drive.id,
    startSoc: null, endSoc: null, maxSpeedKmh: null,
  }))).sort((a, b) => b.startAt - a.startAt);
}

/** 本应用没有记录到的行程，从新到旧，合并过的已经拆开；旧版服务器没有，读不到时为空 */
export async function fetchEarlierDrives(): Promise<DriveRecord[]> {
  return apiList<DriveRecord>("/api/earlier-drives", "drives").then(legsOf, () => []);
}

/** 全部充电和换电，从新到旧，包括按行程推算的充电；接口一次最多给 500 条 */
export async function fetchEnergySessions(): Promise<EnergySessionRecord[]> {
  const all: EnergySessionRecord[] = [];
  for (;;) {
    const page = await apiList<EnergySessionRecord>(`/api/energy-sessions?limit=500&offset=${all.length}`, "sessions");
    all.push(...page);
    if (page.length < 500) return all;
  }
}

/** 按前后两段行程的电量推算的充电，没有准确时间；地点是前一段行程的终点，花费按那里的围栏电价估算 */
export const isEstimated = (session: EnergySessionRecord) => session.source === "trips";

export interface TimelineData {
  /** 从新到旧 */
  items: TimelineItem[];
  /** 蔚来只有每天的里程、没有单次行程的日子，各开了多少公里 */
  unlistedKm: Map<string, number>;
}

/** 旧版服务器没有，读不到时为空 */
async function fetchUnlistedKm(): Promise<Map<string, number>> {
  try {
    const body = (await (await localFetch("/api/statistics")).json()) as { statistics?: VehicleStatistics };
    return new Map(body.statistics?.days.flatMap(({ day, driveUnlistedKm }): Array<[string, number]> => driveUnlistedKm ? [[day, driveUnlistedKm]] : []));
  } catch {
    return new Map();
  }
}

export async function fetchTimelineData(): Promise<TimelineData> {
  const [drives, earlier, sessions, states, unlistedKm] = await Promise.all([
    apiList<DriveRecord>("/api/drives?limit=100000", "drives"),
    fetchEarlierDrives(),
    fetchEnergySessions(),
    apiList<VehicleStateRecord>("/api/vehicle-states?earlier=1", "states"),
    fetchUnlistedKm(),
  ]);
  return { items: buildTimeline([...drives, ...earlier], sessions, states), unlistedKm };
}

/** 以前的行程在换电站断开，这么短的停留就是换电本身 */
const STATION_STOP = 20 * 60_000;

export function buildTimeline(
  drives: DriveRecord[],
  sessions: EnergySessionRecord[],
  states: VehicleStateRecord[],
): TimelineItem[] {
  const items: TimelineItem[] = [];
  for (const drive of drives) {
    items.push({
      key: `drive:${drive.id}`,
      kind: "drive",
      id: drive.id,
      startAt: drive.startAt,
      endAt: drive.endAt,
      durationMin: drive.durationMin,
      startSoc: drive.startSoc,
      endSoc: drive.endSoc,
      startRangeKm: drive.startRangeKm,
      endRangeKm: drive.endRangeKm,
      distanceKm: drive.distanceKm,
      energyKwh: drive.energyKwh,
      maxPowerW: null,
      avgSpeedKmh: drive.avgSpeedKmh,
      maxSpeedKmh: drive.maxSpeedKmh,
      title: t`驾驶`,
      subtitle: driveRoute(drive),
      cost: null,
      currency: "CNY",
      orderNo: null,
      address: null,
      latitude: drive.endLat ?? drive.startLat,
      longitude: drive.endLng ?? drive.startLng,
      drive,
      session: null,
      parked: null,
    });
  }
  for (const session of sessions) {
    if (session.kind !== "charge" && session.kind !== "swap") continue;
    const place = session.stationName || session.geofenceName || session.address;
    const station = isEstimated(session) ? [t`推算`, place].filter(Boolean).join(" · ") : session.stationName || session.address || session.geofenceName;
    items.push({
      key: `${session.kind}:${session.id}`,
      kind: session.kind,
      id: session.id,
      startAt: session.startAt,
      endAt: session.endAt,
      durationMin: session.durationMin,
      startSoc: session.startSoc,
      endSoc: session.endSoc,
      startRangeKm: session.startRangeKm,
      endRangeKm: session.endRangeKm,
      distanceKm: null,
      energyKwh: session.energyKwh,
      maxPowerW: session.maxPowerW,
      avgSpeedKmh: null,
      maxSpeedKmh: null,
      title: session.kind === "swap" ? t`换电` : t`充电`,
      subtitle: station,
      cost: session.cost,
      currency: session.currency || "CNY",
      orderNo: session.orderNo,
      address: session.address,
      latitude: session.lat,
      longitude: session.lng,
      drive: null,
      session,
      parked: null,
    });
  }
  const own = drives.filter(drive => !drive.fromNio);
  // 以前的停车和期间推算的充电编号相同，只留充电；有订单的知道准确时间，停车也留着
  const charged = new Set(sessions.filter(isEstimated).map(session => session.id));
  const swaps = sessions.filter(session => session.kind === "swap");
  for (const state of states) {
    if (state.state !== "parked") continue;
    if (state.id.startsWith("nio-")) {
      const atStation = state.endAt !== null && state.endAt - state.startAt <= STATION_STOP
        && swaps.some(swap => swap.startAt >= state.startAt - STATION_STOP && swap.startAt <= state.endAt!);
      if (charged.has(state.id) || atStation) continue;
    // 合并的行程包含中途的停车
    } else if (own.some(drive => state.startAt >= drive.startAt && state.endAt !== null && state.endAt <= drive.endAt)) continue;
    items.push({
      key: `parked:${state.id}`,
      kind: "parked",
      id: state.id,
      startAt: state.startAt,
      endAt: state.endAt,
      durationMin: minutesBetween(state.startAt, state.endAt),
      startSoc: state.startSoc,
      endSoc: state.endSoc,
      startRangeKm: state.startRangeKm,
      endRangeKm: state.endRangeKm,
      distanceKm: null,
      energyKwh: null,
      maxPowerW: null,
      avgSpeedKmh: null,
      maxSpeedKmh: null,
      title: t`停车`,
      subtitle: state.place,
      cost: null,
      currency: "CNY",
      orderNo: null,
      address: null,
      latitude: state.lat,
      longitude: state.lng,
      drive: null,
      session: null,
      parked: state,
    });
  }
  items.sort((a, b) => b.startAt - a.startAt || a.key.localeCompare(b.key));
  return items;
}

/** 行程的起点和终点，两端都没有名称时为 null */
export function driveRoute(drive: DriveRecord): string | null {
  const start = drive.startPlace ?? drive.startAddress;
  const end = drive.endPlace ?? drive.endAddress;
  return start || end ? `${start || t`未知地点`} → ${end || t`未知地点`}` : null;
}

/** 停放期间掉的电量（百分点）；漏记了行驶或电量反而增加时为 null */
export function parkedLoss(state: VehicleStateRecord): number | null {
  if (state.moved || state.startSoc == null || state.endSoc == null) return null;
  const loss = state.startSoc - state.endSoc;
  return loss >= 0 ? loss : null;
}

/** 平均每天掉多少电；电量只精确到 0.5%，停不满 12 小时算不准 */
export function parkedLossPerDay(state: VehicleStateRecord): number | null {
  const loss = parkedLoss(state);
  const minutes = minutesBetween(state.startAt, state.endAt);
  return loss !== null && minutes !== null && minutes >= 12 * 60 ? loss / minutes * 1440 : null;
}

export function minutesBetween(startAt: number, endAt: number | null): number | null {
  if (endAt == null || !Number.isFinite(endAt) || endAt < startAt) return null;
  return Math.round((endAt - startAt) / 60_000);
}

export function kindLabel(kind: TimelineKind): string {
  switch (kind) {
    case "drive":
      return t`驾驶`;
    case "charge":
      return t`充电`;
    case "swap":
      return t`换电`;
    case "parked":
      return t`停车`;
  }
}

export function fmtDurationFromMin(min: number | null): string {
  if (min == null || !Number.isFinite(min) || min < 0) return "—";
  if (min < 1) return t`不足 1 分钟`;
  if (min >= 48 * 60) return t`${(min / 1440).toFixed(1)} 天`;
  const hours = Math.floor(min / 60);
  const minutes = Math.round(min % 60);
  if (hours === 0) return t`${minutes} 分钟`;
  return minutes ? t`${hours} 小时 ${minutes} 分` : t`${hours} 小时`;
}

export function fmtNumber(value: number | null, digits = 1, unit = ""): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${value.toFixed(digits)}${unit}`;
}

export function fmtMoney(value: number | null, currency: string): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${currency === "CNY" ? "¥" : `${currency} `}${value.toFixed(2)}`;
}

export function fmtSocChange(start: number | null, end: number | null): string {
  if (start == null && end == null) return "—";
  // 车辆上报的电量精确到 0.5%
  const text = (soc: number | null) => soc == null ? "—" : `${Math.round(soc * 10) / 10}%`;
  return `${text(start)} → ${text(end)}`;
}
