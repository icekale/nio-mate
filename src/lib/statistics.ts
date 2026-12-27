import { localFetch } from "./local-api";

export interface MonthStatistics {
  month: string;
  chargeCount: number;
  chargeEnergyKwh: number;
  chargeCost: number;
  swapCount: number;
  swapCost: number;
  parkingCost: number;
  driveCount: number;
  driveDistanceKm: number;
  driveMinutes: number;
  driveEnergyKwh: number;
  longestDriveKm: number;
  odometerStartKm: number | null;
  odometerEndKm: number | null;
}

/** 只包含有行程或补能的日期 */
export interface DayStatistics {
  day: string;
  chargeCount: number;
  swapCount: number;
  energyCost: number;
  driveCount: number;
  driveDistanceKm: number;
}

export interface VehicleStatistics {
  months: MonthStatistics[];
  days: DayStatistics[];
  /** 每次充电和换电，旧的在前 */
  bills: EnergyBill[];
  /** 已完成的维保，新的在前 */
  maintenance: MaintenanceRecord[];
}

export interface MaintenanceRecord {
  orderNo: string;
  day: string;
  items: string[];
  shop: string | null;
  status: string;
  finished: boolean;
  /** 蔚来的订单里没有金额，由车主填写；null 表示不知道，与 ¥0 不同 */
  cost: number | null;
}

/** 当前车辆的维保记录，新的在前；读不到时为空 */
export async function fetchMaintenance(): Promise<MaintenanceRecord[]> {
  try {
    const res = await localFetch("/api/maintenance");
    return res.ok ? ((await res.json()) as { records?: MaintenanceRecord[] }).records ?? [] : [];
  } catch {
    return [];
  }
}

export interface EnergyBill {
  day: string;
  kind: "charge" | "swap";
  place: string | null;
  /** null 表示不知道费用，与 ¥0 不同 */
  cost: number | null;
}

export interface Place {
  name: string;
  count: number;
  cost: number;
  /** 其中没有费用记录的次数 */
  missing: number;
  bills: EnergyBill[];
}

export interface PeriodStatistics {
  /** 选中年份时为 12 个月，全部时为每年一格 */
  buckets: Array<MonthStatistics & { label: string }>;
  total: MonthStatistics;
}

export interface VehicleEntry {
  name: string;
  selected: boolean;
  statistics: VehicleStatistics;
}

/** 账号下每辆车的统计；同名车辆加序号，已不在车辆列表里的车没有名称 */
export async function fetchStatistics(): Promise<VehicleEntry[]> {
  const res = await localFetch("/api/statistics?vehicles=all");
  if (!res.ok) throw new Error(`无法读取统计 (${res.status})`);
  const body = (await res.json()) as { vehicles?: Array<Omit<VehicleEntry, "name"> & { name: string | null }> };
  return nameVehicles(body.vehicles ?? []);
}

export function nameVehicles(vehicles: Array<Omit<VehicleEntry, "name"> & { name: string | null }>): VehicleEntry[] {
  const names = vehicles.map(vehicle => vehicle.name?.trim() || "其他车辆");
  return vehicles.map((vehicle, i) => {
    const same = names.filter(name => name === names[i]).length > 1;
    return { ...vehicle, name: names[i] + (same ? ` · ${names.slice(0, i + 1).filter(name => name === names[i]).length}` : "") };
  });
}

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
      swapCount: entry.swapCount + row.swapCount,
      energyCost: entry.energyCost + row.energyCost,
      driveCount: entry.driveCount + row.driveCount,
      driveDistanceKm: entry.driveDistanceKm + row.driveDistanceKm,
    } : row);
  }
  return {
    months: [...new Set(months.map(row => row.month))].sort()
      .map(month => ({ ...merge(month, months.filter(row => row.month === month)), odometerStartKm: null, odometerEndKm: null })),
    days: [...days.values()].sort((a, b) => a.day.localeCompare(b.day)),
    bills: all.flatMap(stats => stats.bills).sort((a, b) => a.day.localeCompare(b.day)),
    maintenance: all.flatMap(stats => stats.maintenance).sort((a, b) => b.day.localeCompare(a.day)),
  };
}

/** 各车里程表增长之和；都没有读数时为 null */
export function odometerGrowth(all: VehicleStatistics[], prefix: string): number | null {
  const growth = all.flatMap(stats => {
    const { odometerStartKm, odometerEndKm } = periodTotal(stats, prefix);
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
    chargeEnergyKwh: sum(row => row.chargeEnergyKwh),
    chargeCost: sum(row => row.chargeCost),
    swapCount: sum(row => row.swapCount),
    swapCost: sum(row => row.swapCost),
    parkingCost: sum(row => row.parkingCost),
    driveCount: sum(row => row.driveCount),
    driveDistanceKm: sum(row => row.driveDistanceKm),
    driveMinutes: sum(row => row.driveMinutes),
    driveEnergyKwh: sum(row => row.driveEnergyKwh),
    longestDriveKm: Math.max(0, ...rows.map(row => row.longestDriveKm)),
    odometerStartKm: starts.length ? Math.min(...starts) : null,
    odometerEndKm: ends.length ? Math.max(...ends) : null,
  };
}

/** 有数据的年份，新的在前 */
export function statisticsYears(stats: VehicleStatistics): string[] {
  return [...new Set(stats.months.map(row => row.month.slice(0, 4)))].sort().reverse();
}

/** `prefix` 为 `2026` 或 `2026-10` */
export function periodTotal(stats: VehicleStatistics, prefix: string): MonthStatistics {
  return merge(prefix, stats.months.filter(row => row.month.startsWith(prefix)));
}

/** 按地点归类，去得多的在前 */
export function groupPlaces(bills: EnergyBill[]): Place[] {
  const places = new Map<string, Place>();
  for (const bill of bills) {
    const name = bill.place ?? "未记录地点";
    const place = places.get(name) ?? { name, count: 0, cost: 0, missing: 0, bills: [] };
    place.count += 1;
    place.cost += bill.cost ?? 0;
    place.missing += bill.cost === null ? 1 : 0;
    place.bills.push(bill);
    places.set(name, place);
  }
  return [...places.values()].sort((a, b) => b.count - a.count || b.cost - a.cost);
}

export function periodStatistics(stats: VehicleStatistics, year: string | null): PeriodStatistics {
  const rows = stats.months.filter(row => !year || row.month.startsWith(year));
  const inPeriod = (prefix: string) => merge(prefix, rows.filter(row => row.month.startsWith(prefix)));
  const years = statisticsYears(stats).map(Number);
  const buckets = year
    ? Array.from({ length: 12 }, (_, i) => ({
      ...inPeriod(`${year}-${String(i + 1).padStart(2, "0")}`), label: `${i + 1}月`,
    }))
    // 中间没有记录的年份也占一格，避免看起来是连续的
    : years.length ? Array.from({ length: years[0] - years[years.length - 1] + 1 }, (_, i) => {
      const label = String(years[years.length - 1] + i);
      return { ...inPeriod(label), label };
    }) : [];
  return {
    buckets,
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
