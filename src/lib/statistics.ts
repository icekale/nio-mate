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
  stations: Array<{ month: string; name: string; count: number; cost: number }>;
}

export interface PeriodStatistics {
  /** 选中年份时为 12 个月，全部时为每年一格 */
  buckets: Array<MonthStatistics & { label: string }>;
  total: MonthStatistics;
  stations: Array<{ name: string; count: number; cost: number }>;
}

export async function fetchStatistics(): Promise<VehicleStatistics> {
  const res = await localFetch("/api/statistics");
  if (!res.ok) throw new Error(`无法读取统计 (${res.status})`);
  const body = (await res.json()) as { statistics?: VehicleStatistics };
  return body.statistics ?? { months: [], days: [], stations: [] };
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

export function periodStations(stats: VehicleStatistics, prefix: string): PeriodStatistics["stations"] {
  const stations = new Map<string, { name: string; count: number; cost: number }>();
  for (const row of stats.stations) {
    if (!row.month.startsWith(prefix)) continue;
    const entry = stations.get(row.name) ?? { name: row.name, count: 0, cost: 0 };
    entry.count += row.count;
    entry.cost += row.cost;
    stations.set(row.name, entry);
  }
  return [...stations.values()].sort((a, b) => b.count - a.count || b.cost - a.cost);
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
    stations: periodStations(stats, year ?? ""),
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
