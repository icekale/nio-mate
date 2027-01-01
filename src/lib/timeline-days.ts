import { t } from "../../apps/web/i18n.js";
import { clock } from "../../apps/web/access.js";
import { localDayKey } from "./date-utils";
import { regionOf } from "./places";
import { shiftDay, type Span } from "./statistics";
import { isEstimated, parkedLoss, type TimelineItem } from "./timeline";

/** 一条记录占用的时间；`end` 总有值 */
export interface Stretch { item: TimelineItem; start: number; end: number }

/** 时间线上的一行：一天，或者一直停着的连续几天 */
export interface DayRow {
  first: string;
  last: string;
  /** 这一天的起止时间；合并的几天只用 `stay` */
  from: number;
  to: number;
  /** 与这一天有交集的记录，从早到晚 */
  stretches: Stretch[];
  /** 整天都停着时是哪一次停车 */
  stay: Stretch | null;
}

const dayTime = (key: string) => {
  const [y, m, d] = key.split("-").map(Number);
  return new Date(y, m - 1, d).getTime();
};

/** 推算的充电只知道停了多久，不知道充了多久，画成停车 */
export const standing = (item: TimelineItem) => item.kind === "parked" || (!!item.session && isEstimated(item.session));

/** 正在停的一次，结束时间是最后一次采样；这么久以内有采样就当它还停着 */
const SEEN = 12 * 3600_000;

/** `items` 从新到旧；返回的行也从新到旧。跨过零点的记录在经过的每一天都有 */
export function dayRows(items: TimelineItem[], { first, last }: Span, now = clock()): DayRow[] {
  const days = new Map<string, Stretch[]>();
  // 没有结束时间的停车一直到下一次开车，后面没开过车就是到现在
  let driven = now;
  for (const item of items) {
    const end = Math.max(item.startAt, item.endAt ?? (item.kind === "parked" ? driven : item.startAt));
    if (item.kind === "drive") driven = item.startAt;
    const stretch = { item, start: item.startAt, end };
    const begin = localDayKey(item.startAt);
    const finish = localDayKey(Math.max(item.startAt, end - 1));
    for (let day = begin < first ? first : begin; day <= finish && day <= last; day = shiftDay(day, 1)) {
      const list = days.get(day);
      if (list) list.unshift(stretch);
      else days.set(day, [stretch]);
    }
  }
  const rows: DayRow[] = [];
  for (const day of [...days.keys()].sort().reverse()) {
    const stretches = days.get(day)!;
    const [from, to] = [dayTime(day), dayTime(shiftDay(day, 1))];
    const only = stretches.length === 1 ? stretches[0] : null;
    const stay = only && standing(only.item) && only.start < from && only.end >= (to > now ? now - SEEN : to) ? only : null;
    const later = rows[rows.length - 1];
    if (stay && later?.stay?.item === stay.item) later.first = day;
    else rows.push({ first: day, last: day, from, to, stretches, stay });
  }
  return rows;
}

/** 在一天里的位置，百分比 */
export function placeOf({ start, end }: Stretch, { from, to }: DayRow): { left: number; width: number } {
  const [begin, finish] = [Math.max(start, from), Math.min(end, to)];
  return { left: (begin - from) / (to - from) * 100, width: Math.max(0, finish - begin) / (to - from) * 100 };
}

export interface CurvePoint { at: number; item: TimelineItem; edge: "start" | "end" | "cut"; soc: number }

/** 一天的电量变化，取每条记录开始和结束时的读数。跨零点的记录按比例估算零点的值；停着时电量变多，不知道是几点充的，不估算 */
export function dayCurve({ stretches, from, to }: DayRow): CurvePoint[] {
  const points = stretches.flatMap(({ item, start, end }) => {
    const { startSoc } = item;
    // 只有下单时间时，车可能还在去换电站的路上。新电池的电量由下一段行程的起点给出。
    const endSoc = item.kind === "swap" && item.endAt === null ? null : item.endSoc;
    const cut = (at: number): CurvePoint[] => startSoc === null || endSoc === null || end <= start || standing(item) && endSoc > startSoc ? []
      : [{ at, item, edge: "cut", soc: startSoc + (endSoc - startSoc) * (at - start) / (end - start) }];
    return [
      ...(start < from ? cut(from) : startSoc === null ? [] : [{ at: start, item, edge: "start" as const, soc: startSoc }]),
      ...(end > to ? cut(to) : endSoc === null ? [] : [{ at: end, item, edge: "end" as const, soc: endSoc }]),
    ];
  }).sort((a, b) => a.at - b.at);
  // 同一时刻停车和行程的读数可能不同，以行程和补能的为准
  return points.filter(point => !standing(point.item) || !points.some(other => !standing(other.item) && Math.abs(other.at - point.at) < 60_000));
}

/** 电量曲线的刻度：整齐的数值，把这一天的变化放大到看得清 */
export function socTicks(points: CurvePoint[]): number[] {
  const values = points.map(point => point.soc);
  const [low, high] = [Math.min(...values), Math.max(...values)];
  for (const step of [5, 10, 20, 25]) {
    const from = Math.floor(low / step) * step;
    const count = Math.max(2, Math.ceil((high - from) / step));
    if (count <= 3) { const start = Math.min(from, 100 - count * step); return Array.from({ length: count + 1 }, (_, i) => start + i * step); }
  }
  return [0, 50, 100];
}

export interface Totals {
  km: number;
  /** `km` 里只有每天的里程、没有单次行程的部分 */
  unlistedKm: number;
  drives: number;
  driveMinutes: number;
  /** 不含推算的 */
  charges: number;
  /** 推算的充电有几度；没有时为 0 */
  estimatedKwh: number;
  swaps: number;
  cost: number;
  /** 没有花费记录的补能次数 */
  unpriced: number;
  /** 停放掉电合计，百分点 */
  loss: number;
}

export function totalsOf(items: TimelineItem[], unlistedKm = 0): Totals {
  const total: Totals = { km: unlistedKm, unlistedKm, drives: 0, driveMinutes: 0, charges: 0, estimatedKwh: 0, swaps: 0, cost: 0, unpriced: 0, loss: 0 };
  for (const item of items) {
    if (item.kind === "drive") {
      total.drives += 1;
      total.km += item.distanceKm ?? 0;
      total.driveMinutes += item.durationMin ?? 0;
    } else if (item.parked) total.loss += parkedLoss(item.parked) ?? 0;
    else {
      if (item.session && isEstimated(item.session)) total.estimatedKwh += item.energyKwh ?? 0;
      else total[item.kind === "swap" ? "swaps" : "charges"] += 1;
      total.cost += item.cost ?? 0;
      total.unpriced += item.cost === null ? 1 : 0;
    }
  }
  return total;
}

/** 按开始的日期分好，顺序不变 */
export function itemsByDay(items: TimelineItem[]): Map<string, TimelineItem[]> {
  const days = new Map<string, TimelineItem[]>();
  for (const item of items) {
    const day = localDayKey(item.startAt);
    const list = days.get(day);
    if (list) list.push(item);
    else days.set(day, [item]);
  }
  return days;
}

export const itemsWithin = (days: Map<string, TimelineItem[]>, { first, last }: Span) =>
  [...days].flatMap(([day, items]) => day >= first && day <= last ? items : []);

/** 一段时间里只有每天里程的部分 */
export const unlistedWithin = (days: Map<string, number>, { first, last }: Span) =>
  [...days].reduce((sum, [day, km]) => day >= first && day <= last ? sum + km : sum, 0);

/** 每百公里电耗 */
export const per100 = ({ energyKwh, distanceKm }: TimelineItem) => energyKwh !== null && distanceKm ? energyKwh / distanceKm * 100 : null;

/** 电量只精确到 0.5%，路太短电耗不准 */
const STEADY_KM = 15;

/** 一天依次去过的地方，不写省市区，跨了城市才写到了哪个城市。前一段的终点就是下一段的起点时只写一次；太多时只留头尾 */
export function dayPlaces(items: TimelineItem[]): string[] {
  const names = items.flatMap(({ drive }) => drive ? [drive.startPlace ?? drive.startAddress, drive.endPlace ?? drive.endAddress] : []);
  const stops = names.filter(name => !!name).map(name => {
    const region = regionOf(name);
    return { city: region && (region.city ?? region.province), spot: region ? region.spot || region.district || region.city || name! : name! };
  }).filter((stop, i, all) => !i || stop.spot !== all[i - 1].spot || stop.city !== all[i - 1].city);
  const several = new Set(stops.flatMap(stop => stop.city ?? [])).size > 1;
  let city: string | null = null;
  const places = stops.map(stop => {
    const entered = several && stop.city && stop.city !== city;
    city = stop.city ?? city;
    return entered && stop.spot !== stop.city ? `${stop.city} · ${stop.spot}` : stop.spot;
  });
  return places.length > 5 ? [...places.slice(0, 3), t`途中 ${places.length - 4} 处`, places[places.length - 1]] : places;
}

/** 值得注意的行程：这段时间里最远的一次，和电耗明显高于平时的 */
export function driveTags(items: TimelineItem[]): Map<string, string> {
  const drives = items.filter(item => item.kind === "drive");
  const tags = new Map<string, string>();
  const steady = drives.filter(item => (item.distanceKm ?? 0) >= STEADY_KM && per100(item) && !item.drive?.tripId);
  if (steady.length >= 10) {
    const usual = steady.map(item => per100(item)!).sort((a, b) => a - b)[Math.floor(steady.length / 2)];
    for (const item of steady) if (per100(item)! >= usual * 1.3) tags.set(item.key, t`电耗比平时高`);
  }
  if (drives.length >= 5) tags.set(drives.reduce((a, b) => (b.distanceKm ?? 0) > (a.distanceKm ?? 0) ? b : a).key, t`最远一次`);
  return tags;
}
