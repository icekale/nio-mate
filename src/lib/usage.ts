import { groupPlaces, periodTotal, type DayStatistics, type MonthStatistics, type VehicleStatistics } from "./statistics";

const DAY = 86_400_000;

/** 日期只作日历计算，统一用 UTC，不受浏览器时区影响 */
const utc = (day: string) => Date.parse(`${day}T00:00:00Z`);
const key = (ts: number) => new Date(ts).toISOString().slice(0, 10);

export const shanghaiToday = (now = Date.now()) => key(now + 8 * 3600_000);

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

/** 0 表示没有，1–4 按与最大值的比例分档 */
export function heatLevel(value: number, max: number): number {
  return value > 0 && max > 0 ? Math.min(4, Math.floor(value / max * 4) + 1) : 0;
}

const number = (value: number, digits = 0) => value.toLocaleString("zh-CN", { maximumFractionDigits: digits });
const signed = (value: number, text: (value: number) => string) => (value > 0 ? "多 " : "少 ") + text(Math.abs(value));
const active = (row: MonthStatistics) => row.driveCount + row.swapCount + row.chargeCount > 0;

export function dayText(row: DayStatistics | undefined): string {
  if (!row) return "没有记录";
  return [
    row.driveCount ? `行驶 ${row.driveCount} 次、${number(row.driveDistanceKm, 1)} km` : "",
    row.swapCount ? `换电 ${row.swapCount} 次` : "",
    row.chargeCount ? `充电 ${row.chargeCount} 次` : "",
    row.energyCost ? `补能 ¥${number(row.energyCost)}` : "",
  ].filter(Boolean).join("，");
}

/** 还没过完的一期与上一期同样长的一段相比，例如本月 1–12 日对上月 1–12 日。
 *  行程、换电和充电开始记录的时间不同，上一期没有从头记录的不比较；有费用缺失时不比较花费 */
export function comparedToDate(stats: VehicleStatistics, period: string, today = shanghaiToday()): string | null {
  const isMonth = period.length === 7;
  const before = isMonth ? shiftMonth(period, -1) : String(Number(period) - 1);
  const firstDay = isMonth ? "-01" : "-01-01";
  const from = before + firstDay;
  const end = key(utc(period + firstDay) - DAY);
  // 上个月没有这一天时比到月底
  const same = before + today.slice(before.length);
  const until = same < end ? same : end;
  const both = <T extends { day: string }>(rows: T[]) =>
    [rows.filter(row => row.day.startsWith(period) && row.day <= today), rows.filter(row => row.day >= from && row.day <= until)];
  // 上一期的头两天之内就有记录，才算从头开始
  const covered = (first: string | undefined) => first !== undefined && utc(first) <= utc(from) + DAY;
  const change = (name: string, difference: number, text: (value: number) => string) =>
    name + (Math.round(difference) ? signed(Math.round(difference), text) : "持平");
  const parts: string[] = [];
  if (covered(stats.days.find(row => row.driveCount > 0)?.day)) {
    const [now, then] = both(stats.days).map(rows => rows.reduce((sum, row) => sum + row.driveDistanceKm, 0));
    parts.push(change("行驶", now - then, value => `${number(value)} km`));
  }
  const known = (["swap", "charge"] as const).filter(kind => covered(stats.bills.find(bill => bill.kind === kind)?.day));
  const [now, then] = both(stats.bills);
  for (const kind of known) {
    const count = (bills: typeof now) => bills.filter(bill => bill.kind === kind).length;
    if (count(now) + count(then)) parts.push(change(kind === "swap" ? "换电" : "充电", count(now) - count(then), value => `${value} 次`));
  }
  const bills = [...now, ...then];
  if (bills.length && bills.every(bill => bill.cost !== null && known.includes(bill.kind))) {
    const cost = (list: typeof now) => list.reduce((sum, bill) => sum + bill.cost!, 0);
    parts.push(change("补能花费", cost(now) - cost(then), value => `¥${number(value)}`));
  }
  return parts.length ? `比上${isMonth ? "个月" : "一年"}同期${parts.join("，")}。` : null;
}

/** 一个月（`2026-10`）或一年（`2026`）的回顾，每项一句；没有数据的项目不出现 */
export function periodReview(stats: VehicleStatistics, period: string, today = shanghaiToday()): string[] {
  const total = periodTotal(stats, period);
  if (!active(total)) return [];
  const isMonth = period.length === 7;
  const lines: string[] = [];
  if (total.driveCount) {
    lines.push(`行驶 ${number(total.driveDistanceKm)} km，共 ${number(total.driveCount)} 次；最长一次 ${number(total.longestDriveKm, 1)} km。`);
    const days = stats.days.filter(row => row.day.startsWith(period));
    const top = days.reduce((best, row) => row.driveDistanceKm > best.driveDistanceKm ? row : best);
    lines.push(`开得最多的一天是 ${Number(top.day.slice(5, 7))} 月 ${Number(top.day.slice(8))} 日，${number(top.driveDistanceKm, 1)} km。`);
  }
  if (total.swapCount) {
    const [station] = groupPlaces(stats.bills.filter(bill => bill.kind === "swap" && bill.place && bill.day.startsWith(period)));
    lines.push(`换电 ${number(total.swapCount)} 次，花费 ¥${number(total.swapCost)}${station?.count > 1 ? `；去得最多的是${station.name}，${station.count} 次` : ""}。`);
  }
  if (total.chargeCount) lines.push(`充电 ${number(total.chargeCount)} 次，约 ${number(total.chargeEnergyKwh, 1)} kWh，花费 ¥${number(total.chargeCost)}。`);
  if (total.parkingCost) lines.push(`停车费约 ¥${number(total.parkingCost)}。`);

  // 还没过完的月份和年份与完整的上一期没有可比性
  const previous = periodTotal(stats, isMonth ? shiftMonth(period, -1) : String(Number(period) - 1));
  if (!today.startsWith(period) && active(previous)) {
    const swaps = total.swapCount - previous.swapCount;
    const cost = Math.round(total.swapCost + total.chargeCost - previous.swapCost - previous.chargeCost);
    const changes = [
      total.driveCount && previous.driveCount && Math.round(total.driveDistanceKm - previous.driveDistanceKm)
        ? `行驶${signed(total.driveDistanceKm - previous.driveDistanceKm, value => `${number(value)} km`)}` : "",
      swaps ? `换电${signed(swaps, value => `${value} 次`)}` : "",
      cost ? `补能花费${signed(cost, value => `¥${number(value)}`)}` : "",
    ].filter(Boolean);
    lines.push(changes.length ? `比上${isMonth ? "个月" : "一年"}${changes.join("，")}。` : `与上${isMonth ? "个月" : "一年"}持平。`);
  }
  const running = today.startsWith(period) && comparedToDate(stats, period, today);
  if (running) lines.push(running);
  return lines;
}
