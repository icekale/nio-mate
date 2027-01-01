import { locale, t } from "../../apps/web/i18n.js";
import { clock } from "../../apps/web/access.js";
import {
  chargeText, groupPlaces, inPeriod, periodTotal, pricedSince, shiftDay, unpricedCharges, type DayStatistics, type MonthStatistics, type Span, type VehicleStatistics,
} from "./statistics";

const DAY = 86_400_000;

/** 日期只作日历计算，统一用 UTC，不受浏览器时区影响 */
const utc = (day: string) => Date.parse(`${day}T00:00:00Z`);
const key = (ts: number) => new Date(ts).toISOString().slice(0, 10);

export const shanghaiToday = (now = clock()) => key(now + 8 * 3600_000);

/** 从周一开始的若干周，首尾补 null */
export function weeksBetween(first: string, last: string): Array<Array<string | null>> {
  const days: Array<string | null> = Array((new Date(utc(first)).getUTCDay() + 6) % 7).fill(null);
  for (let ts = utc(first); ts <= utc(last); ts += DAY) days.push(key(ts));
  while (days.length % 7) days.push(null);
  return Array.from({ length: days.length / 7 }, (_, i) => days.slice(i * 7, i * 7 + 7));
}

export const monthWeeks = (month: string) => {
  const [year, index] = month.split("-").map(Number);
  return weeksBetween(`${month}-01`, key(Date.UTC(year, index, 0)));
};

export function shiftMonth(month: string, by: number): string {
  const [year, index] = month.split("-").map(Number);
  return key(Date.UTC(year, index - 1 + by, 1)).slice(0, 7);
}

/** 这一天所在的一周，周一到周日 */
export function weekOf(day: string): Span {
  const first = shiftDay(day, -((new Date(utc(day)).getUTCDay() + 6) % 7));
  return { first, last: shiftDay(first, 6) };
}

/** 截至今天的若干天，包含今天 */
export const lastDays = (count: number, today = shanghaiToday()): Span => ({ first: shiftDay(today, 1 - count), last: today });

/** 日历颜色的三个分界：少的三成、中间四成、多的两成半、最多的半成。按最大值的比例分时，一次长途就会让其他日子都成最浅的颜色 */
export function heatCuts(values: number[]): number[] {
  const sorted = values.filter(value => value > 0).sort((a, b) => a - b);
  return [0.3, 0.7, 0.95].map(share => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * share))] ?? 0);
}

/** 0 表示没有，1–4 看超过几个分界 */
export const heatLevel = (value: number, cuts: number[]): number => value > 0 ? 1 + cuts.filter(cut => value > cut).length : 0;

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const signed = (value: number, text: (value: number) => string) => (value > 0 ? t`多 ` : t`少 `) + text(Math.abs(value));
const active = (row: MonthStatistics) => row.driveDistanceKm > 0 || row.driveCount + row.swapCount + row.chargeCount > 0;

export const NO_RECORD = t`没有记录`;

/** 当天的行程和补能；只有停车的日子算没有记录 */
export function dayText(row: DayStatistics | undefined): string {
  if (!row) return NO_RECORD;
  return [
    row.driveCount ? t`行驶 ${row.driveCount} 次、${number(row.driveDistanceKm, 1)} km`
      : row.driveDistanceKm ? t`行驶 ${number(row.driveDistanceKm, 1)} km` : "",
    row.swapCount ? t`换电 ${row.swapCount} 次` : "",
    row.chargeCount ? t`充电 ${chargeText(row)}` : "",
    row.energyCost ? t`补能 ¥${number(row.energyCost)}` : "",
  ].filter(Boolean).join(t`，`) || NO_RECORD;
}

/** 上一期的叫法；若干天只用于一周 */
const PREVIOUS = { month: t`上个月‖对比`, year: t`上一年`, week: t`上周` };
const kindOf = (period: string | Span) => typeof period !== "string" ? "week" : period.length === 7 ? "month" : "year";

/** 还没过完的一期与上一期同样长的一段相比，例如本月 1–12 日对上月 1–12 日；过完的一周与整个上周相比。
 *  行程、换电和充电开始记录的时间不同，上一期没有从头记录的不比较；有费用缺失时不比较花费 */
export function comparedToDate(stats: VehicleStatistics, period: string | Span, today = shanghaiToday()): string | null {
  let from: string;
  let until: string;
  if (typeof period !== "string") {
    from = shiftDay(period.first, -7);
    until = shiftDay(today < period.last ? today : period.last, -7);
  } else {
    const isMonth = period.length === 7;
    const before = isMonth ? shiftMonth(period, -1) : String(Number(period) - 1);
    const firstDay = isMonth ? "-01" : "-01-01";
    from = before + firstDay;
    const end = shiftDay(period + firstDay, -1);
    // 上个月没有这一天时比到月底
    const same = before + today.slice(before.length);
    until = same < end ? same : end;
  }
  const both = <T extends { day: string }>(rows: T[]) =>
    [rows.filter(row => inPeriod(row.day, period) && row.day <= today), rows.filter(row => row.day >= from && row.day <= until)];
  // 上一期的头两天之内就有记录，才算从头开始
  const covered = (first: string | undefined) => first !== undefined && utc(first) <= utc(from) + DAY;
  const change = (name: string, difference: number, text: (value: number) => string) =>
    name + (Math.round(difference) ? signed(Math.round(difference), text) : t`持平‖接名称`);
  const parts: string[] = [];
  if (covered(stats.days.find(row => row.driveDistanceKm > 0)?.day)) {
    const [now, then] = both(stats.days).map(rows => rows.reduce((sum, row) => sum + row.driveDistanceKm, 0));
    parts.push(change(t`行驶`, now - then, value => `${number(value)} km`));
  }
  const known = (["swap", "charge"] as const).filter(kind =>
    covered(kind === "charge" && stats.chargesSince ? stats.chargesSince : stats.bills.find(bill => bill.kind === kind)?.day));
  const [now, then] = both(stats.bills);
  const estimates = both(stats.days).map(rows => rows.reduce((sum, row) => sum + (row.chargeEstimatedCount ?? 0), 0));
  for (const kind of known) {
    // 有推算的充电时，次数不能比
    if (kind === "charge" && estimates[0] + estimates[1]) continue;
    const count = (bills: typeof now) => bills.filter(bill => bill.kind === kind).length;
    if (count(now) + count(then)) parts.push(change(kind === "swap" ? t`换电` : t`充电`, count(now) - count(then), value => t`${value} 次`));
  }
  const bills = [...now, ...then];
  // 旧版服务器不列出推算的充电，那些没有费用
  const listed = bills.filter(bill => bill.estimated).length === estimates[0] + estimates[1];
  if (bills.length && listed && bills.every(bill => bill.cost !== null && known.includes(bill.kind))) {
    const cost = (list: typeof now) => list.reduce((sum, bill) => sum + bill.cost!, 0);
    parts.push(change(t`补能花费`, cost(now) - cost(then), value => `¥${number(value)}`));
  }
  return parts.length ? t`比${PREVIOUS[kindOf(period)]}${inPeriod(today, period) ? t`同期` : ""}${parts.join(t`，`)}。` : null;
}

/** 一周、一个月（`2026-10`）或一年（`2026`）的回顾，每项一句；没有数据的项目不出现 */
export function periodReview(stats: VehicleStatistics, period: string | Span, today = shanghaiToday()): string[] {
  const total = periodTotal(stats, period);
  if (!active(total)) return [];
  const lines: string[] = [];
  if (total.driveDistanceKm) {
    // 最早的几个月只有每天的里程，次数和最长一次只来自有单次记录的部分
    lines.push(t`行驶 ${number(total.driveDistanceKm)} km${(total.driveCount
      ? t`，${total.driveUnlistedKm ? t`有单次记录的` : t`共`} ${number(total.driveCount)} 次；最长一次 ${number(total.longestDriveKm, 1)} km。` : t`。`)}`);
    const days = stats.days.filter(row => inPeriod(row.day, period));
    const top = days.reduce((best, row) => row.driveDistanceKm > best.driveDistanceKm ? row : best);
    lines.push(t`开得最多的一天是 ${Number(top.day.slice(5, 7))} 月 ${Number(top.day.slice(8))} 日，${number(top.driveDistanceKm, 1)} km。`);
  }
  if (total.swapCount) {
    const [station] = groupPlaces(stats.bills.filter(bill => bill.kind === "swap" && bill.place && inPeriod(bill.day, period)));
    lines.push(t`换电 ${number(total.swapCount)} 次，花费 ¥${number(total.swapCost)}${station?.count > 1 ? t`；去得最多的是${station.name}，${station.count} 次` : ""}。`);
  }
  const estimated = total.chargeEstimatedCount ?? 0;
  const unpriced = unpricedCharges(stats, period);
  if (total.chargeCount) lines.push(t`充电${estimated ? "" : t` ${number(total.chargeCount)} 次，`}约 ${number(total.chargeEnergyKwh, 1)} kWh${estimated ? t`（含按行程推算的）` : ""}，${unpriced < total.chargeCount ? t`花费 ¥${number(total.chargeCost)}${unpriced ? t` 起` : ""}` : t`没有花费记录`}。`);
  if (total.parkingCost) lines.push(t`停车费约 ¥${number(total.parkingCost)}。`);

  const running = inPeriod(today, period);
  if (typeof period !== "string" || running) {
    const change = comparedToDate(stats, period, today);
    return change ? [...lines, change] : lines;
  }
  const before = period.length === 7 ? shiftMonth(period, -1) : String(Number(period) - 1);
  const previous = periodTotal(stats, before);
  if (active(previous)) {
    // 上一期的充电没有从头记录时，花费不能比较
    const start = before + (period.length === 7 ? "-01" : "-01-01");
    const since = pricedSince(stats);
    const priced = !(total.chargeCount + previous.chargeCount) || !unpriced && !unpricedCharges(stats, before) && (!since || utc(since) <= utc(start) + DAY);
    const swaps = total.swapCount - previous.swapCount;
    const cost = priced ? Math.round(total.swapCost + total.chargeCost - previous.swapCost - previous.chargeCost) : 0;
    const changes = [
      total.driveDistanceKm && previous.driveDistanceKm && Math.round(total.driveDistanceKm - previous.driveDistanceKm)
        ? t`行驶${signed(total.driveDistanceKm - previous.driveDistanceKm, value => `${number(value)} km`)}` : "",
      swaps ? t`换电${signed(swaps, value => t`${value} 次`)}` : "",
      cost ? t`补能花费${signed(cost, value => `¥${number(value)}`)}` : "",
    ].filter(Boolean);
    if (changes.length) lines.push(t`比${PREVIOUS[kindOf(period)]}${changes.join(t`，`)}。`);
    else if (priced) lines.push(t`与${PREVIOUS[kindOf(period)]}持平。`);
  }
  return lines;
}
