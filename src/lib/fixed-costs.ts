import { t } from "../../apps/web/i18n.js";
import type { VehicleStatistics } from "./statistics";

const DAY = 86_400_000;
/** 里程太短时每公里的数字没有意义 */
const MIN_KM = 500;

export interface FixedCost {
  kind: "battery" | "insurance" | "other";
  name: string;
  amount: number;
  /** `once` 填了结束日期时平摊到这段时间，没填就算在开始那天 */
  per: "month" | "year" | "once";
  from: string;
  /** null 表示一直继续 */
  to: string | null;
  /** 来自蔚来账单的租金：已出账单、办了省钱包（以银行扣款为准）、这一期还没出账单。车主填写的没有这一项 */
  bill?: "billed" | "wallet" | "expected";
}

/** 用来对比的油车。没有填的（null）按车型和所在省份的油价自动取 */
export interface Fuel { litersPer100Km: number | null; pricePerLiter: number | null; province: string | null }

/** `fuel` 没有填写时为 null，旧版服务器没有这一项 */
export interface FixedCosts { pickedUp: string | null; costs: FixedCost[]; fuel?: Fuel | null }

export const KIND_NAMES: Record<FixedCost["kind"], string> = { battery: t`电池租金`, insurance: t`保险`, other: t`其他固定支出` };

/** 日期只作日历计算，统一用 UTC，不受浏览器时区影响 */
const utc = (day: string) => Date.parse(`${day}T00:00:00Z`);
const parts = (day: string) => day.split("-").map(Number);

/** 从 `begin` 到 `end`（不含）的一期里，落在 first–last 的天数占多少 */
function share(begin: number, end: number, first: number, last: number): number {
  return Math.max(0, Math.min(end, last + DAY) - Math.max(begin, first)) / (end - begin);
}

/** 一笔固定支出摊到 first–last（含首尾）的金额 */
export function fixedCostBetween(cost: FixedCost, first: string, last: string): number {
  const [from, to] = [utc(cost.from), cost.to === null ? Infinity : utc(cost.to)];
  if (cost.per === "once") return cost.amount * share(from, (cost.to === null ? from : to) + DAY, utc(first), utc(last));
  const [low, high] = [Math.max(from, utc(first)), Math.min(to, utc(last))];
  // 月租按自然月，整月正好是一个月的钱；年费从开始那天起每满一年算一期
  const [year, month, day] = parts(cost.from);
  const start = (i: number) => cost.per === "month" ? Date.UTC(year, month - 1 + i, 1) : Date.UTC(year + i, month - 1, day);
  let total = 0;
  for (let i = 0; start(i) <= high; i++) total += cost.amount * share(start(i), start(i + 1), low, high);
  return total;
}

export const fixedTotal = (costs: FixedCost[], first: string, last: string) =>
  costs.reduce((sum, cost) => sum + fixedCostBetween(cost, first, last), 0);

/** first–last 里最早有固定支出的日期 */
export function fixedStart(costs: FixedCost[], first: string, last: string): string | null {
  const days = costs.filter(cost => fixedCostBetween(cost, first, last) > 0).map(cost => cost.from > first ? cost.from : first);
  return days.length ? days.reduce((a, b) => a < b ? a : b) : null;
}

export interface RentRun { from: string; to: string; amount: number; periods: number; bill: NonNullable<FixedCost["bill"]> }

/** 金额相同、前后相接的账单合成一行，新的在前 */
export function rentRuns(costs: FixedCost[]): RentRun[] {
  const runs: RentRun[] = [];
  for (const { from, to, amount, bill } of costs.filter(cost => cost.bill).sort((a, b) => a.from.localeCompare(b.from))) {
    const run = runs[runs.length - 1];
    if (run && run.bill === bill && run.amount === amount && utc(run.to) + DAY === utc(from)) {
      run.to = to!;
      run.periods += 1;
    } else runs.push({ from, to: to!, amount, periods: 1, bill: bill! });
  }
  return runs.reverse();
}

export interface FixedPerKm {
  perKm: number;
  /** 里程表读数，几辆车时为合计 */
  km: number;
  cars: number;
  /** 提车一个多月后才开始有记录的项目，之前可能漏填 */
  late: Array<{ kind: FixedCost["kind"]; from: string }>;
}

/** 提车以来的固定支出除以里程表读数；没有填提车日期或没有里程的车不算 */
export function fixedPerKm(all: VehicleStatistics[], today: string): FixedPerKm | null {
  const cars = all.flatMap(({ fixedCosts, months }) => {
    const km = Math.max(0, ...months.map(row => row.odometerEndKm ?? 0));
    if (!fixedCosts?.pickedUp || !fixedCosts.costs.length || km < MIN_KM) return [];
    const { pickedUp, costs } = fixedCosts;
    const first = (rows: FixedCost[]) => rows.map(cost => cost.from).reduce((a, b) => a < b ? a : b);
    const late = (["battery", "insurance"] as const).flatMap(kind => {
      const rows = costs.filter(cost => cost.kind === kind);
      return rows.length && utc(first(rows)) - utc(pickedUp) > 31 * DAY ? [{ kind, from: first(rows) }] : [];
    });
    return [{ km, cost: fixedTotal(costs, first(costs), today), late }];
  });
  if (!cars.length) return null;
  const km = cars.reduce((sum, car) => sum + car.km, 0);
  return { perKm: cars.reduce((sum, car) => sum + car.cost, 0) / km, km, cars: cars.length, late: cars.flatMap(car => car.late) };
}
