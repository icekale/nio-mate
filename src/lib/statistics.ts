import { locale, t } from "../../apps/web/i18n.js";
import { median } from "../../apps/web/modules/core.js";
import type { AssistedDriving } from "./assisted";
import { fixedTotal, type FixedCosts } from "./fixed-costs";
import { localFetch, ofCar } from "./local-api";
import type { MonthCheck, OrderCheck } from "./reconcile";

export interface MonthStatistics {
  month: string;
  chargeCount: number;
  /** `chargeCount` 里按前后两段行程的电量推算的；旧版服务器没有 */
  chargeEstimatedCount?: number;
  chargeEnergyKwh: number;
  chargeCost: number;
  swapCount: number;
  swapCost: number;
  /** 换电用权益、优惠券和补贴抵掉的钱；旧版服务器没有 */
  swapSaved?: number;
  parkingCost: number;
  driveCount: number;
  driveDistanceKm: number;
  /** 其中只有每天的里程、没有单次行程的部分，只在最早的几个月；旧版服务器没有 */
  driveUnlistedKm?: number;
  driveMinutes: number;
  driveEnergyKwh: number;
  /** `driveEnergyKwh` 对应的里程：以前的行程只有一部分读了耗电；旧版服务器没有 */
  driveMeasuredKm?: number;
  longestDriveKm: number;
  odometerStartKm: number | null;
  odometerEndKm: number | null;
  /** 蔚来统计的全部耗电（含停车）和同期里程；旧版服务器没有 */
  usedKwh?: number;
  usedKm?: number;
  /** 蔚来记下的急加速、急减速和急转弯次数，以及有这些记录的里程；旧版服务器没有 */
  accelerations?: number;
  brakings?: number;
  turns?: number;
  habitKm?: number;
}

/** 只包含有行程或补能的日期 */
export interface DayStatistics {
  day: string;
  chargeCount: number;
  /** `chargeCount` 里按前后两段行程的电量推算的；旧版服务器没有 */
  chargeEstimatedCount?: number;
  chargeEnergyKwh: number;
  swapCount: number;
  /** 见 `MonthStatistics` */
  swapSaved?: number;
  energyCost: number;
  driveCount: number;
  driveDistanceKm: number;
  /** 其中只有每天的里程、没有单次行程的部分，只在最早的几个月；旧版服务器没有 */
  driveUnlistedKm?: number;
  driveMinutes: number;
  driveEnergyKwh: number;
  /** `driveEnergyKwh` 对应的里程：以前的行程只有一部分读了耗电；旧版服务器没有 */
  driveMeasuredKm?: number;
  longestDriveKm: number;
  /** 停车费（不含按月付的）、全部耗电和驾驶习惯，见 `MonthStatistics`；旧版服务器没有 */
  parkingCost?: number;
  usedKwh?: number;
  usedKm?: number;
  accelerations?: number;
  brakings?: number;
  turns?: number;
  habitKm?: number;
  /** 当天每次行程的里程；旧版服务器没有 */
  driveDistancesKm?: number[];
}

/** 连续的若干天，包含首尾 */
export interface Span { first: string; last: string }
/** 一年（`2026`）、一个月（`2026-10`）、连续的若干天，或全部（null） */
export type Period = string | Span | null;

export const shiftDay = (day: string, by: number) => new Date(Date.parse(`${day}T00:00:00Z`) + by * 86_400_000).toISOString().slice(0, 10);

export const monthEnd = (month: string) => new Date(Date.UTC(Number(month.slice(0, 4)), Number(month.slice(5)), 0)).toISOString().slice(0, 10);

export const inPeriod = (day: string, period: Period) => period === null
  || (typeof period === "string" ? day.startsWith(period) : day >= period.first && day <= period.last);

export interface VehicleStatistics {
  /** 本应用从哪天开始记录。更早的行程来自蔚来，更早的充电按行程推算；旧版服务器没有 */
  recordedSince?: string | null;
  /** 从哪天起知道每次充电，包括推算的；旧版服务器没有 */
  chargesSince?: string | null;
  months: MonthStatistics[];
  days: DayStatistics[];
  /** 每次有记录的充电和换电，旧的在前；不含推算的充电 */
  bills: EnergyBill[];
  /** 已完成的维保，新的在前 */
  maintenance: MaintenanceRecord[];
  /** 车主填写的租金、保险等；旧版服务器没有 */
  fixedCosts?: FixedCosts;
  /** 所在省份的 95 号油价；旧版服务器没有 */
  fuelPrice?: FuelPrice;
  /** 蔚来统计的辅助驾驶用量；还没读到时为 null，旧版服务器没有 */
  assistedDriving?: AssistedDriving | null;
  /** 过完的月份和蔚来的月报比，旧的在前；第一次导入完才有，几辆车合计时和旧版服务器没有 */
  checks?: MonthCheck[];
  /** 换电花费和订单比；没有订单时为 null */
  orderCheck?: OrderCheck | null;
}

export interface FuelPrice {
  /** 车主选的，没选时为常去的地方所在的省份；认不出来时为 null */
  province: string | null;
  provinces: string[];
  /** `from` 起每升多少元，旧的在前 */
  prices: Array<{ from: string; price: number }>;
}

export interface MaintenanceRecord {
  orderNo: string;
  day: string;
  items: string[];
  shop: string | null;
  status: string;
  finished: boolean;
  /** 车主填写的优先，没填时为蔚来账单的实付；null 表示不知道，与 ¥0 不同 */
  cost: number | null;
  /** 蔚来的账单：实付，以及权益和卡券抵扣；没读到时为 null，旧版服务器没有 */
  bill?: { paid: number; deducted: number } | null;
}

/** 当前车辆的维保记录，新的在前；旧版服务器没有。读不到时报错，不然页面会当作没有 */
export async function fetchMaintenance(car?: string): Promise<MaintenanceRecord[]> {
  const res = await localFetch("/api/maintenance", ofCar(car));
  // 401：还没有登录，和没有订单一样
  if (res.status === 404 || res.status === 401) return [];
  if (!res.ok) throw new Error(t`无法读取维保记录 (${res.status})`);
  return ((await res.json()) as { records?: MaintenanceRecord[] }).records ?? [];
}

export interface EnergyBill {
  day: string;
  kind: "charge" | "swap";
  place: string | null;
  /** null 表示不知道费用，与 ¥0 不同 */
  cost: number | null;
  /** 按前后两段行程的电量推算的充电，花费按围栏的电价估算；旧版服务器没有，也不列出这些充电 */
  estimated?: boolean;
}

export interface Place {
  name: string;
  /** 不含推算的充电 */
  count: number;
  cost: number;
  /** 其中没有费用记录的次数 */
  missing: number;
  bills: EnergyBill[];
}

export interface PeriodStatistics {
  /** 选中年份时为 12 个月，全部时为每年一格；若干天时按长短每天、每月或每年一格 */
  buckets: Array<MonthStatistics & { label: string; tick: string; period: string | Span; fixedCost: number }>;
  by: "day" | "month" | "year";
  total: MonthStatistics;
}

export interface VehicleEntry {
  name: string;
  model?: string | null;
  selected: boolean;
  /** false 表示有记录、但不在账号里的车；旧版服务器没有 */
  listed?: boolean;
  /** 不在账号里的车才有，用来改是否计入合计 */
  key?: string;
  /** 车主不让它计入合计 */
  leftOut?: boolean;
  statistics: VehicleStatistics;
}

/** 计入合计的车；正在看的那辆总是算 */
export const countedVehicles = <T extends { selected?: boolean; leftOut?: boolean }>(vehicles: T[]) => vehicles.filter(car => car.selected || !car.leftOut);

/** 从月初到月底的一个月或几个月；正在过的这个月到今天为止，也算整月 */
export const wholeMonths = ({ first, last }: Span, today: string) => first.endsWith("-01") && (last === monthEnd(last.slice(0, 7)) || last === today);

/** 一段时间里没有费用记录的充电次数；旧版服务器不列出推算的充电，那些也没有费用 */
export function unpricedCharges(stats: VehicleStatistics, period: Period): number {
  const charges = stats.bills.filter(bill => bill.kind === "charge" && inPeriod(bill.day, period));
  const estimated = stats.days.reduce((sum, row) => sum + (inPeriod(row.day, period) ? row.chargeEstimatedCount ?? 0 : 0), 0);
  return charges.filter(bill => bill.cost === null).length + estimated - charges.filter(bill => bill.estimated).length;
}

/** 从哪天起知道每次充电的度数和花费：旧版服务器推算的没有花费，要从开始记录那天算起 */
export const pricedSince = (stats: VehicleStatistics) =>
  (stats.bills.some(bill => bill.estimated) || !stats.months.some(row => row.chargeEstimatedCount) ? stats.chargesSince : null) ?? stats.recordedSince ?? null;

/** 账号下每辆车的统计；同名车辆加序号，已不在车辆列表里的车没有名称 */
export async function fetchStatistics(): Promise<VehicleEntry[]> {
  const res = await localFetch("/api/statistics?vehicles=all");
  if (!res.ok) throw new Error(t`无法读取统计 (${res.status})`);
  const body = (await res.json()) as { vehicles?: Array<Omit<VehicleEntry, "name"> & { name: string | null }> };
  return nameVehicles(body.vehicles ?? []);
}

export function nameVehicles<T extends { name: string | null }>(vehicles: T[]): Array<T & { name: string }> {
  const names = vehicles.map(vehicle => vehicle.name?.trim() || t`老伙伴`);
  return vehicles.map((vehicle, i) => {
    const same = names.filter(name => name === names[i]).length > 1;
    return { ...vehicle, name: names[i] + (same ? ` · ${names.slice(0, i + 1).filter(name => name === names[i]).length}` : "") };
  });
}

type Charged = Pick<DayStatistics, "chargeCount" | "chargeEstimatedCount" | "chargeEnergyKwh">;

/** 本应用记录到的充电次数。推算的不算：中间没开车的几次会合成一次，每次充多少也不知道，只有总度数可信 */
export const recordedCharges = (row: Charged) => row.chargeCount - (row.chargeEstimatedCount ?? 0);

/** 充电的合计：每次都有记录时写次数，有推算的只写度数；没有充电时为空 */
export function chargeText(row: Charged): string {
  if (!row.chargeCount) return "";
  return row.chargeEstimatedCount ? t`约 ${row.chargeEnergyKwh.toLocaleString(locale, { maximumFractionDigits: 0 })} kWh` : t`${row.chargeCount.toLocaleString(locale)} 次`;
}

const measuredKm = (row: MonthStatistics | DayStatistics) => row.driveMeasuredKm ?? row.driveDistanceKm;

const DAY_EXTRAS = ["swapSaved", "parkingCost", "usedKwh", "usedKm", "accelerations", "brakings", "turns", "habitKm"] as const;

/** 多辆车合计。里程表读数不能跨车合并，里程增长用 `odometerGrowth` */
export function combineStatistics(all: VehicleStatistics[]): VehicleStatistics {
  if (all.length === 1) return all[0];
  const months = all.flatMap(stats => stats.months);
  const days = new Map<string, DayStatistics>();
  for (const row of all.flatMap(stats => stats.days)) {
    const entry = days.get(row.day);
    days.set(row.day, entry ? {
      day: row.day,
      chargeCount: entry.chargeCount + row.chargeCount,
      chargeEstimatedCount: (entry.chargeEstimatedCount ?? 0) + (row.chargeEstimatedCount ?? 0),
      chargeEnergyKwh: entry.chargeEnergyKwh + row.chargeEnergyKwh,
      swapCount: entry.swapCount + row.swapCount,
      energyCost: entry.energyCost + row.energyCost,
      driveCount: entry.driveCount + row.driveCount,
      driveDistanceKm: entry.driveDistanceKm + row.driveDistanceKm,
      driveUnlistedKm: (entry.driveUnlistedKm ?? 0) + (row.driveUnlistedKm ?? 0),
      driveMinutes: entry.driveMinutes + row.driveMinutes,
      driveEnergyKwh: entry.driveEnergyKwh + row.driveEnergyKwh,
      driveMeasuredKm: measuredKm(entry) + measuredKm(row),
      longestDriveKm: Math.max(entry.longestDriveKm, row.longestDriveKm),
      ...Object.fromEntries(DAY_EXTRAS.map(key => [key, (entry[key] ?? 0) + (row[key] ?? 0)])),
    } : row);
  }
  return {
    // 每辆车都开始记录之后，合计才是完整的
    recordedSince: all.flatMap(stats => stats.recordedSince ?? []).sort().pop() ?? null,
    chargesSince: all.flatMap(stats => stats.chargesSince ?? []).sort().pop() ?? null,
    months: [...new Set(months.map(row => row.month))].sort()
      .map(month => ({ ...merge(month, months.filter(row => row.month === month)), odometerStartKm: null, odometerEndKm: null })),
    days: [...days.values()].sort((a, b) => a.day.localeCompare(b.day)),
    bills: all.flatMap(stats => stats.bills).sort((a, b) => a.day.localeCompare(b.day)),
    maintenance: all.flatMap(stats => stats.maintenance).sort((a, b) => b.day.localeCompare(a.day)),
    fixedCosts: { pickedUp: null, costs: all.flatMap(stats => stats.fixedCosts?.costs ?? []) },
  };
}

/** 各车里程表增长之和；都没有读数，或不是整月时为 null */
export function odometerGrowth(all: VehicleStatistics[], period: string | Span, today = ""): number | null {
  const growth = all.flatMap(stats => {
    const { odometerStartKm, odometerEndKm } = periodTotal(stats, period, today);
    return odometerStartKm === null || odometerEndKm === null ? [] : odometerEndKm - odometerStartKm;
  });
  return growth.length ? growth.reduce((sum, km) => sum + km, 0) : null;
}

function merge(month: string, rows: MonthStatistics[]): MonthStatistics {
  const sum = (pick: (row: MonthStatistics) => number) => rows.reduce((total, row) => total + pick(row), 0);
  const starts = rows.flatMap(row => row.odometerStartKm ?? []);
  const ends = rows.flatMap(row => row.odometerEndKm ?? []);
  return {
    month,
    chargeCount: sum(row => row.chargeCount),
    chargeEstimatedCount: sum(row => row.chargeEstimatedCount ?? 0),
    chargeEnergyKwh: sum(row => row.chargeEnergyKwh),
    chargeCost: sum(row => row.chargeCost),
    swapCount: sum(row => row.swapCount),
    swapCost: sum(row => row.swapCost),
    swapSaved: sum(row => row.swapSaved ?? 0),
    parkingCost: sum(row => row.parkingCost),
    driveCount: sum(row => row.driveCount),
    driveDistanceKm: sum(row => row.driveDistanceKm),
    driveUnlistedKm: sum(row => row.driveUnlistedKm ?? 0),
    driveMinutes: sum(row => row.driveMinutes),
    driveEnergyKwh: sum(row => row.driveEnergyKwh),
    driveMeasuredKm: sum(measuredKm),
    usedKwh: sum(row => row.usedKwh ?? 0),
    usedKm: sum(row => row.usedKm ?? 0),
    accelerations: sum(row => row.accelerations ?? 0),
    brakings: sum(row => row.brakings ?? 0),
    turns: sum(row => row.turns ?? 0),
    habitKm: sum(row => row.habitKm ?? 0),
    longestDriveKm: Math.max(0, ...rows.map(row => row.longestDriveKm)),
    odometerStartKm: starts.length ? Math.min(...starts) : null,
    odometerEndKm: ends.length ? Math.max(...ends) : null,
  };
}

/** 有数据的年份，新的在前；给出 `today` 时也算上只有固定支出的年份 */
export function statisticsYears(stats: VehicleStatistics, today?: string): string[] {
  const years = new Set(stats.months.map(row => row.month.slice(0, 4)));
  for (const cost of today ? stats.fixedCosts?.costs ?? [] : []) {
    const last = cost.per === "once" && cost.to === null ? cost.from : cost.to ?? today!;
    for (let year = Number(cost.from.slice(0, 4)); year <= Number((last < today! ? last : today!).slice(0, 4)); year++) years.add(String(year));
  }
  return [...years].sort().reverse();
}

/** 这几天里按月统计、分不到每一天的停车费：按月付的，或者旧版服务器给的 */
export function monthlyParking(stats: VehicleStatistics, span: Span): boolean {
  return stats.months.some(row => row.parkingCost > 0 && row.month >= span.first.slice(0, 7) && row.month <= span.last.slice(0, 7)
    && row.parkingCost - stats.days.reduce((sum, day) => sum + (day.day.startsWith(row.month) ? day.parkingCost ?? 0 : 0), 0) > 0.01);
}

/** 里程表和按月付的停车费只按月统计，连续若干天的合计里没有。整月的若干天照按月的算，和选年份时是同一个数，要给出 `today` */
export function periodTotal(stats: VehicleStatistics, period: string | Span, today = ""): MonthStatistics {
  if (typeof period === "string") return merge(period, stats.months.filter(row => row.month.startsWith(period)));
  if (wholeMonths(period, today)) return merge(period.first, stats.months.filter(row => row.month >= period.first.slice(0, 7) && row.month <= period.last.slice(0, 7)));
  const bills = stats.bills.filter(bill => inPeriod(bill.day, period));
  const cost = (kind: EnergyBill["kind"]) => bills.reduce((sum, bill) => sum + (bill.kind === kind ? bill.cost ?? 0 : 0), 0);
  const days = stats.days.filter(row => inPeriod(row.day, period))
    .map(row => ({ ...row, month: row.day, swapCost: 0, chargeCost: 0, parkingCost: row.parkingCost ?? 0, odometerStartKm: null, odometerEndKm: null }));
  return { ...merge(period.first, days), swapCost: cost("swap"), chargeCost: cost("charge") };
}

/** 折算一年至少要有这么多天，几天的里程说明不了什么 */
const MIN_YEAR_DAYS = 30;

/** 每次开多远、每天开多远。天数从第一次行程算起，不开车的日子也算；没有单次行程时为 null。
 *  几辆车合计时用同一段天数，不把各车的平均相加：先后开的两辆车会被当成一直同时在开 */
export function driveSummary(all: VehicleStatistics[], period: Period, today: string): { typicalKm: number; longestKm: number; perDayKm: number; perYearKm: number | null } | null {
  const [from, to] = typeof period === "string" ? [`${period}-01-01`, `${period}-12-31`] : period ? [period.first, period.last] : ["", today];
  const first = all.flatMap(stats => stats.days.find(row => row.driveDistanceKm > 0)?.day ?? []).sort()[0];
  if (!first) return null;
  const [begin, end] = [first > from ? first : from, to < today ? to : today];
  const days = all.flatMap(stats => stats.days.filter(row => row.day >= begin && row.day <= end));
  const distances = days.flatMap(row => row.driveDistancesKm ?? []);
  if (!distances.length) return null;
  const length = Math.round((Date.parse(end) - Date.parse(begin)) / 86_400_000) + 1;
  const perDayKm = days.reduce((sum, row) => sum + row.driveDistanceKm, 0) / length;
  return {
    typicalKm: median(distances), longestKm: distances.reduce((most, km) => Math.max(most, km), 0), perDayKm,
    perYearKm: length >= MIN_YEAR_DAYS ? perDayKm * 365 : null,
  };
}

/** 里程太短时，一两次就会左右每百公里的次数 */
const MIN_HABIT_KM = 100;
export interface DrivingHabits { accelerations: number; brakings: number; turns: number }

/** 每百公里急加速、急减速和急转弯几次；里程太短，或蔚来没有这些记录时为 null */
export function drivingHabits(row: MonthStatistics): DrivingHabits | null {
  const km = row.habitKm ?? 0;
  const per100 = (count: number | undefined) => (count ?? 0) / km * 100;
  return km >= MIN_HABIT_KM ? { accelerations: per100(row.accelerations), brakings: per100(row.brakings), turns: per100(row.turns) } : null;
}

/** 按地点归类，去得多的在前 */
export function groupPlaces(bills: EnergyBill[]): Place[] {
  const places = new Map<string, Place>();
  for (const bill of bills) {
    const name = bill.place ?? t`未记录地点`;
    const place = places.get(name) ?? { name, count: 0, cost: 0, missing: 0, bills: [] };
    place.count += bill.estimated ? 0 : 1;
    place.cost += bill.cost ?? 0;
    place.missing += bill.cost === null ? 1 : 0;
    place.bills.push(bill);
    places.set(name, place);
  }
  return [...places.values()].sort((a, b) => b.count - a.count || b.cost - a.cost);
}

/** 最多一个月时每天一格，两年以内每月一格，更长时每年一格；首尾的月份和年份可能不完整 */
export function spanBuckets({ first, last }: Span): { by: PeriodStatistics["by"]; spans: Array<Span & { label: string; tick: string }> } {
  const count = (Date.parse(last) - Date.parse(first)) / 86_400_000 + 1;
  const by = count <= 31 ? "day" : last.slice(0, 7) < `${Number(first.slice(0, 4)) + 2}${first.slice(4, 7)}` ? "month" : "year";
  const spans: Array<Span & { label: string; tick: string }> = [];
  for (let day = first; day <= last;) {
    const [year, month] = [day.slice(0, 4), Number(day.slice(5, 7))];
    const end = by === "day" ? day : by === "month" ? monthEnd(day.slice(0, 7)) : `${year}-12-31`;
    const label = by === "day" ? `${month}/${Number(day.slice(8))}` : by === "month" ? t`${year} 年 ${month} 月` : year;
    spans.push({ first: day, last: end < last ? end : last, label, tick: label });
    day = shiftDay(end, 1);
  }
  if (by === "day") spans.forEach((row, i) => { row.tick = spans.length <= 12 || (spans.length - 1 - i) % 5 === 0 ? row.label : ""; });
  // 一年以内逐月写，更长时每季写一个
  if (by === "month") for (const row of spans) {
    const month = Number(row.first.slice(5, 7));
    row.tick = spans.length > 12 && (month - 1) % 3 ? "" : month === 1 && spans.length > 1 ? row.first.slice(0, 4) : t`${month}月`;
  }
  return { by, spans };
}

/** `today` 是固定支出算到的那天；不给就不算固定支出 */
export function periodStatistics(stats: VehicleStatistics, year: Period, today = ""): PeriodStatistics {
  const fixed = (first: string, last: string) => today ? fixedTotal(stats.fixedCosts?.costs ?? [], first, last < today ? last : today) : 0;
  if (year && typeof year !== "string") {
    const { by, spans } = spanBuckets(year);
    const buckets = spans.map(({ label, tick, ...span }) => ({ ...periodTotal(stats, span, today), fixedCost: fixed(span.first, span.last), label, tick, period: span }));
    return { buckets, by, total: periodTotal(stats, year, today) };
  }
  const rows = stats.months.filter(row => !year || row.month.startsWith(year));
  const bucket = (prefix: string) => ({
    ...merge(prefix, rows.filter(row => row.month.startsWith(prefix))), period: prefix,
    fixedCost: prefix.length === 4 ? fixed(`${prefix}-01-01`, `${prefix}-12-31`) : fixed(`${prefix}-01`, monthEnd(prefix)),
  });
  const years = statisticsYears(stats, today).map(Number);
  const named = <T,>(row: T, label: string) => ({ ...row, label, tick: label });
  const buckets = year
    ? Array.from({ length: 12 }, (_, i) => named(bucket(`${year}-${String(i + 1).padStart(2, "0")}`), t`${i + 1}月`))
    // 中间没有记录的年份也占一格，避免看起来是连续的
    : years.length ? Array.from({ length: years[0] - years[years.length - 1] + 1 }, (_, i) => {
      const label = String(years[years.length - 1] + i);
      return named(bucket(label), label);
    }) : [];
  return {
    buckets,
    by: year ? "month" : "year",
    total: merge(year ?? "all", rows),
  };
}

/** 坐标轴刻度：从 0 开始的整齐数值，最多 5 个 */
export function axisTicks(max: number): number[] {
  if (!(max > 0)) return [0, 1];
  const raw = max / 4;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = Math.max(1, [1, 2, 5, 10].map(n => n * power).find(n => n >= raw) ?? raw);
  return Array.from({ length: Math.ceil(max / step) + 1 }, (_, i) => i * step);
}
