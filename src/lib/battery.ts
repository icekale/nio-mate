import { drivenKm, median } from "../../apps/web/modules/core.js";
import { localFetch } from "./local-api";
import { isEstimated, type DriveRecord, type EnergySessionRecord } from "./timeline";

export interface BatteryDay { day: string; fullRangeKm: number | null; mileage: number | null }
/** 满电能存几度，取当月的中位数；`km` 是到当月底为止用这块电池开了多少 */
export interface CapacityMonth { month: string; kwh: number; km: number }
/** 当月开始的、6 小时以上的停车，不含期间充电或换电的 */
export interface StandingMonth { month: string; stays: number; hours: number; lostSoc: number }
export interface BatteryHistory {
  days: BatteryDay[];
  dwellMinutes: number[];
  /** 现在这块电池什么时候换上的，没有换电记录为 null。以下三项旧版服务器没有 */
  swappedAt?: number | null;
  /** 只有现在这块电池的，旧的在前 */
  capacity?: CapacityMonth[];
  standing?: StandingMonth[];
}

export async function getJson<T>(path: string, key: string): Promise<T> {
  const res = await localFetch(path);
  const body = (await res.json().catch(() => ({}))) as Record<string, unknown>;
  if (!res.ok || body.ok === false) throw new Error(typeof body.error === "string" ? body.error : `读取失败 (${res.status})`);
  return body[key] as T;
}

export interface RealRange {
  full: number;
  samples: number;
  /** 按车外温度每 5 °C 一档，冷的在前 */
  temperatures: Array<{ from: number; full: number; samples: number }>;
}

/** 按实际行驶里程和电量下降推算的满电续航；样本太少时为 null */
export function realRange(drives: DriveRecord[]): RealRange | null {
  const samples = drives.flatMap(drive => {
    const used = (drive.startSoc ?? 0) - (drive.endSoc ?? 0);
    const km = drivenKm(drive);
    // 电量只精确到 1%，短途的误差太大
    return used >= 3 && km >= 10 ? [{ full: km / used * 100, temperature: drive.outsideTempAvg }] : [];
  });
  if (samples.length < 3) return null;
  const groups = new Map<number, number[]>();
  for (const { full, temperature } of samples) {
    if (temperature == null) continue;
    const from = Math.floor(temperature / 5) * 5;
    groups.set(from, [...groups.get(from) ?? [], full]);
  }
  return {
    full: median(samples.map(row => row.full)),
    samples: samples.length,
    temperatures: [...groups].sort((a, b) => a[0] - b[0]).map(([from, values]) => ({ from, full: median(values), samples: values.length })),
  };
}

/** 当前气温下的满电续航：同一温度档有 3 次以上行程时用该档，否则用全部行程 */
export function rangeAt(range: RealRange, temperature: number | null | undefined): number {
  const group = temperature == null ? undefined : range.temperatures.find(row => temperature >= row.from && temperature < row.from + 5);
  return group && group.samples >= 3 ? group.full : range.full;
}

/** 最近一次换电之后的满电续航变化：开始一周与最近一周的中位数相比 */
export function batteryChange(days: BatteryDay[], swapDays: string[]): { since: string; first: number; last: number } | null {
  const swapped = swapDays.reduce((latest, day) => day > latest ? day : latest, "");
  const rows = days.filter(row => row.fullRangeKm !== null && row.day > swapped);
  if (rows.length < 14) return null;
  const middle = (part: BatteryDay[]) => median(part.map(row => row.fullRangeKm!));
  return { since: rows[0].day, first: middle(rows.slice(0, 7)), last: middle(rows.slice(-7)) };
}

/** 停车次数太少的月份，一两次异常就会左右结果 */
const MIN_STAYS = 10;

/** 近 12 个月停着时平均每天掉几个百分点，旧的在前；`average` 按停车时间加权。没有足够的停车时为 null */
export function standingLoss(standing: StandingMonth[], today: string): { months: Array<{ month: string; perDay: number; stays: number }>; average: number } | null {
  const first = `${Number(today.slice(0, 4)) - 1}${today.slice(4, 7)}`;
  const rows = standing.filter(row => row.month > first && row.stays >= MIN_STAYS);
  if (!rows.length) return null;
  const perDay = (part: StandingMonth[]) => Math.max(0, part.reduce((sum, row) => sum + row.lostSoc, 0) / part.reduce((sum, row) => sum + row.hours, 0) * 24);
  return { months: rows.map(row => ({ month: row.month, stays: row.stays, perDay: perDay([row]) })), average: perDay(rows) };
}

/** 按电量停留时间给出的充电建议；磷酸铁锂电池需要定期充满校准电量，不怕停在高电量 */
export function dwellAdvice(minutes: number[], lfp: boolean): string {
  const total = minutes.reduce((sum, value) => sum + value, 0);
  const share = (from: number, to: number) => minutes.slice(from, to).reduce((sum, value) => sum + value, 0) / total;
  const percent = (value: number) => `${Math.round(value * 100)}%`;
  if (share(0, 2) > 0.2) return `有 ${percent(share(0, 2))} 的时间电量低于 20%。尽量不要长期低电量停放。`;
  if (lfp) return share(9, 10) < 0.02 ? "记录期间几乎没有充到 90% 以上。磷酸铁锂电池建议每周充满一次，让电量显示保持准确。"
    : "磷酸铁锂电池可以放心充满，每周充满一次能让电量显示保持准确。";
  return share(9, 10) > 0.3 ? `有 ${percent(share(9, 10))} 的时间电量在 90% 以上。平时充到 80–90% 对电池更友好。` : "大部分时间停留在合适的电量区间。";
}

export interface ChargeHabits {
  count: number;
  energyKwh: number;
  fast: number;
  slow: number;
  averageStart: number | null;
  averageEnd: number | null;
  /** 仅统计同时知道电量和费用的充电 */
  pricePerKwh: number | null;
  /** 按前后两段行程的电量推算的次数 */
  estimated: number;
  /** 北京时间每小时开始充电的次数，不含推算的 */
  hours: number[];
}

export function chargeHabits(sessions: EnergySessionRecord[]): ChargeHabits {
  const charges = sessions.filter(session => session.kind === "charge");
  const mean = (values: Array<number | null>) => {
    const known = values.filter((value): value is number => value !== null);
    return known.length ? known.reduce((sum, value) => sum + value, 0) / known.length : null;
  };
  const priced = charges.filter(row => row.cost !== null && (row.energyKwh ?? 0) > 0);
  const energy = (rows: EnergySessionRecord[]) => rows.reduce((sum, row) => sum + (row.energyKwh ?? 0), 0);
  const hours = Array<number>(24).fill(0);
  const recorded = charges.filter(row => !isEstimated(row));
  for (const row of recorded) hours[new Date(row.startAt + 8 * 3600_000).getUTCHours()] += 1;
  return {
    count: charges.length,
    estimated: charges.length - recorded.length,
    energyKwh: energy(charges),
    fast: charges.filter(row => (row.maxPowerW ?? 0) >= 20_000).length,
    slow: charges.filter(row => (row.maxPowerW ?? 0) > 0 && row.maxPowerW! < 20_000).length,
    averageStart: mean(charges.map(row => row.startSoc)),
    averageEnd: mean(charges.map(row => row.endSoc)),
    pricePerKwh: priced.length ? priced.reduce((sum, row) => sum + row.cost!, 0) / energy(priced) : null,
    hours,
  };
}
