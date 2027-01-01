import { t } from "../../apps/web/i18n.js";
import type { CostReview } from "./cost";
import { inPeriod, monthEnd, shiftDay, type Period, type Span, type VehicleStatistics } from "./statistics";

/** 里程太短时，一次短途或停车耗电就会左右每百公里的电耗 */
const MIN_KM = 100;
/** 只看几天时，换没换电全凭碰巧，次数和花费不比 */
export const MIN_COST_DAYS = 28;

const yearBefore = (day: string) => `${Number(day.slice(0, 4)) - 1}${day.slice(4)}`.replace("-02-29", "-02-28");
/** 去年的同一段日子 */
export const spanYearBefore = ({ first, last }: Span): Span => ({ first: yearBefore(first), last: yearBefore(last) });
export const daysIn = ({ first, last }: Span) => (Date.parse(last) - Date.parse(first)) / 86_400_000 + 1;

/** 一年、一个月或若干天的起止日期，不超过今天；看全部时为 null */
export function spanOf(period: Period, today: string): Span | null {
  if (period === null) return null;
  const { first, last } = typeof period !== "string" ? period
    : period.length === 4 ? { first: `${period}-01-01`, last: `${period}-12-31` } : { first: `${period}-01`, last: monthEnd(period) };
  return { first, last: last < today ? last : today };
}

const drivenKm = (stats: VehicleStatistics, span: Span) =>
  stats.days.reduce((sum, row) => sum + (inPeriod(row.day, span) ? row.driveDistanceKm : 0), 0);

/** 去年同一段的里程；那时没有从头记录，或这一段还没开始时为 null */
export function kmYearBefore(stats: VehicleStatistics, span: Span): number | null {
  const then = spanYearBefore(span);
  const first = stats.days.find(row => row.driveDistanceKm > 0)?.day;
  return first === undefined || span.first > span.last || first > shiftDay(then.first, 1) ? null : drivenKm(stats, then);
}

/** 每项一句，例如“比去年同期多 12%”；不能比的为空 */
export interface YearChange { km: string; cost: string; per100: string; swaps: string }

/** 与去年同一段相比。那时没有从头记录，或里程太短时不比。`cost` 是成本回顾里算好的，同一页不算两遍 */
export function yearChange(stats: VehicleStatistics, period: Period, today: string, cost: CostReview["change"]): YearChange | null {
  const span = spanOf(period, today);
  if (!span) return null;
  const then = spanYearBefore(span);
  const whole = typeof period === "string" && span.last === `${period}-12-31`;
  const compared = (change: number, unit: string, more: string, less: string) => whole
    ? change ? t`比上一年${change > 0 ? more : less} ${Math.abs(change)}${unit}` : t`和上一年持平`
    : change ? t`比去年同期${change > 0 ? more : less} ${Math.abs(change)}${unit}` : t`和去年同期持平`;

  const km = kmYearBefore(stats, span);
  const used = (part: Span) => {
    const [km, kwh] = stats.days.reduce(([km, kwh], row) => inPeriod(row.day, part) ? [km + (row.usedKm ?? 0), kwh + (row.usedKwh ?? 0)] : [km, kwh], [0, 0]);
    return km >= MIN_KM && kwh > 0 ? kwh / km * 100 : null;
  };
  const [per100, per100Then] = [used(span), km === null ? null : used(then)];
  const swaps = (part: Span) => stats.bills.filter(bill => bill.kind === "swap" && inPeriod(bill.day, part)).length;
  // 换电订单从第一次换电起就有，那之前有没有换过不知道
  const swapped = daysIn(span) >= MIN_COST_DAYS && (stats.bills.find(bill => bill.kind === "swap")?.day ?? "9999") <= then.first;
  const more = [t`多`, t`少`] as const;
  return {
    km: km ? compared(Math.round((drivenKm(stats, span) / km - 1) * 100), "%", ...more) : "",
    cost: cost ? compared(Math.round(cost.percent), "%", ...more) : "",
    per100: per100 !== null && per100Then !== null ? compared(Math.round((per100 / per100Then - 1) * 100), "%", t`高‖对比`, t`低‖对比`) : "",
    swaps: swapped && swaps(then) ? compared(swaps(span) - swaps(then), t` 次‖对比`, t`多`, t`少‖次数`) : "",
  };
}
