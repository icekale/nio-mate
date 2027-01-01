import { t } from "../../apps/web/i18n.js";
import { kmYearBefore } from "./compare-year";
import { inPeriod, recordedCharges, shiftDay, type DayStatistics, type Span, type VehicleStatistics } from "./statistics";
import { lastDays, shanghaiToday, shiftMonth } from "./usage";

export const TREND_RANGES = { "7": t`近 7 天`, "30": t`近 30 天`, "12": t`近 12 个月`, all: t`全部` };
export type TrendRange = keyof typeof TREND_RANGES;

/** 里程太短时，一次短途或停车耗电就会左右每百公里的电耗 */
const MIN_DAY_KM = 10;
const MIN_MONTH_KM = 100;

export interface TrendBucket extends Span {
  label: string;
  /** 横轴上的短标签，空的不写 */
  tick: string;
  km: number;
  /** 去年同一个月的里程，本月只算到同一天；那时没有从头记录时为 null */
  before: number | null;
  /** 每百公里几度：按天时是行驶电耗，按月时是含停车的综合电耗；没有数据或里程太短时为 null */
  per100: number | null;
  swaps: number;
  /** 不含推算的 */
  charges: number;
  /** 全部充电的度数 */
  chargeKwh: number;
  /** 推算的次数，不显示，只用来说明 */
  estimated: number;
  swapCost: number;
  chargeCost: number;
}

export interface Trends {
  daily: boolean;
  buckets: TrendBucket[];
  per100: number | null;
}

const total = <T>(rows: T[], pick: (row: T) => number) => rows.reduce((sum, row) => sum + pick(row), 0);
const monthLabel = (month: string) => t`${month.slice(0, 4)} 年 ${Number(month.slice(5))} 月`;
const dayLabel = (day: string) => t`${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

function spans(stats: VehicleStatistics, range: TrendRange, today: string): Array<Span & { label: string; tick: string }> {
  if (range === "7" || range === "30") {
    const { first } = lastDays(Number(range), today);
    return Array.from({ length: Number(range) }, (_, i) => {
      const day = shiftDay(first, i);
      const shown = range === "7" || (Number(range) - 1 - i) % 5 === 0;
      return { first: day, last: day, label: dayLabel(day), tick: shown ? `${Number(day.slice(5, 7))}/${Number(day.slice(8))}` : "" };
    });
  }
  const now = today.slice(0, 7);
  const earliest = stats.days[0]?.day.slice(0, 7) ?? now;
  const out = [];
  for (let month = range === "12" ? shiftMonth(now, -11) : earliest; month <= now; month = shiftMonth(month, 1)) {
    out.push({ first: `${month}-01`, last: month === now ? today : shiftDay(`${shiftMonth(month, 1)}-01`, -1), label: monthLabel(month) });
  }
  // 一年以内逐月写，两年以内每季写一个，更长时只写年份
  const every = out.length <= 12 ? 1 : out.length <= 24 ? 3 : 12;
  return out.map(row => {
    const month = Number(row.first.slice(5, 7));
    const year = month === 1 && every > 1;
    return { ...row, tick: (month - 1) % every ? "" : year ? row.first.slice(0, 4) : t`${month}月` };
  });
}

/** 一个时间范围里电耗图和数据表要用的数 */
export function trendsOf(stats: VehicleStatistics, range: TrendRange, today = shanghaiToday()): Trends {
  const daily = range === "7" || range === "30";
  const within = (span: Span) => stats.days.filter(row => inPeriod(row.day, span));
  const drivenKm = (rows: DayStatistics[]) => total(rows, row => row.driveDistanceKm);
  const used = new Map(stats.months.map(row => [row.month, { km: row.usedKm ?? 0, kwh: row.usedKwh ?? 0 }]));
  const energyOf = (rows: DayStatistics[], span: Span) => daily
    ? { km: total(rows, row => row.driveMeasuredKm ?? row.driveDistanceKm), kwh: total(rows, row => row.driveEnergyKwh) }
    : used.get(span.first.slice(0, 7)) ?? { km: 0, kwh: 0 };
  const per100 = ({ km, kwh }: { km: number; kwh: number }) =>
    km >= (daily ? MIN_DAY_KM : MIN_MONTH_KM) && kwh > 0 ? kwh / km * 100 : null;

  const all = spans(stats, range, today);
  const energies: Array<{ km: number; kwh: number }> = [];
  const buckets = all.map(span => {
    const rows = within(span);
    const bills = stats.bills.filter(bill => inPeriod(bill.day, span));
    const cost = (kind: "swap" | "charge") => total(bills, bill => bill.kind === kind ? bill.cost ?? 0 : 0);
    const energy = energyOf(rows, span);
    energies.push(energy);
    return {
      ...span, km: drivenKm(rows), before: range === "12" ? kmYearBefore(stats, span) : null, per100: per100(energy),
      swaps: total(rows, row => row.swapCount), charges: total(rows, recordedCharges), chargeKwh: total(rows, row => row.chargeEnergyKwh), estimated: total(rows, row => row.chargeEstimatedCount ?? 0),
      swapCost: cost("swap"), chargeCost: cost("charge"),
    };
  });
  return { daily, buckets, per100: per100({ km: total(energies, row => row.km), kwh: total(energies, row => row.kwh) }) };
}
