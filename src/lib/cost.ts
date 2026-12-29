import { fixedStart, fixedTotal, KIND_NAMES, type FixedCost } from "./fixed-costs";
import { inPeriod, type EnergyBill, type Period, type VehicleStatistics } from "./statistics";
import { shanghaiToday } from "./usage";

const DAY = 86_400_000;
/** 里程太短时一两次补能就会左右结果 */
const MIN_KM = 500;
const daysBetween = (first: string, last: string) => (Date.parse(last) - Date.parse(first)) / DAY + 1;
const sum = (bills: EnergyBill[]) => bills.reduce((total, bill) => total + (bill.cost ?? 0), 0);

export interface CostReview {
  /** 没有任何已知费用时为 null，与 ¥0 不同 */
  total: number | null;
  parts: Array<{ name: string; tone: "swap" | "charge" | "service" | "parking" | FixedCost["kind"]; cost: number }>;
  /** 没有费用记录、因而未计入合计的次数 */
  missing: number;
  /** 期间没有填写费用的维保次数，同样未计入 */
  missingService: number;
  perMonth: number | null;
  /** 从有行程记录那天算起；里程太短时一两次补能就会左右结果，不显示 */
  perHundredKm: number | null;
  highest: EnergyBill | null;
  /** 与等长的上一期相比；任一期不完整时为 null */
  change: { since: string; difference: number; percent: number } | null;
}

/** first–last 里从第一次行程那天起的里程和补能：更早的补能没有对应的里程 */
function sinceFirstDrive(stats: VehicleStatistics, first: string, last: string) {
  const driven = stats.days.filter(row => row.driveCount && row.day >= first && row.day <= last);
  const from = driven[0]?.day ?? null;
  return {
    from, km: driven.reduce((sum, row) => sum + row.driveDistanceKm, 0),
    bills: from === null ? [] : stats.bills.filter(bill => bill.day >= from && bill.day <= last),
  };
}

export interface FuelSavings {
  /** 几辆车时为最早的一天 */
  from: string;
  km: number;
  /** 同样里程开油车的油费 */
  fuel: number;
  /** 同一段时间实际的补能花费 */
  energy: number;
  /** 没有费用记录、因而没有算进 `energy` 的补能次数 */
  missing: number;
  /** 同一段时间的电池租金，没有从省下的钱里扣 */
  rent: number;
  cars: number;
  /** 里程够长，一两次补能不会左右结果 */
  steady: boolean;
}

/** 与填写的油车相比；没填写或没有行程的车不算，都没有时为 null */
export function fuelSavings(all: VehicleStatistics[], period: Period, today = shanghaiToday()): FuelSavings | null {
  const span = typeof period === "string" ? { first: `${period}-01-01`, last: `${period}-12-31` } : period ?? { first: "", last: today };
  const last = span.last < today ? span.last : today;
  const cars = all.flatMap(stats => {
    const { fuel, costs } = stats.fixedCosts ?? {};
    const { from, km, bills } = sinceFirstDrive(stats, span.first, last);
    if (!fuel || from === null || !km) return [];
    return [{
      from, km, energy: sum(bills), missing: bills.filter(bill => bill.cost === null).length,
      fuel: km / 100 * fuel.litersPer100Km * fuel.pricePerLiter,
      rent: fixedTotal((costs ?? []).filter(cost => cost.kind === "battery"), from, last),
    }];
  });
  if (!cars.length) return null;
  const total = (pick: (car: typeof cars[number]) => number) => cars.reduce((sum, car) => sum + pick(car), 0);
  const km = total(car => car.km);
  return {
    from: cars.map(car => car.from).reduce((a, b) => a < b ? a : b), km, cars: cars.length, steady: km >= MIN_KM * cars.length,
    fuel: total(car => car.fuel), energy: total(car => car.energy), missing: total(car => car.missing), rent: total(car => car.rent),
  };
}

/** 一年（`2026`）、连续若干天或全部时间（null）的支出，固定支出按天分摊到今天；停车费只按月统计，若干天的支出里没有 */
export function costReview(stats: VehicleStatistics, period: Period, today = shanghaiToday()): CostReview {
  const year = typeof period === "string" ? period : null;
  const span = typeof period === "string" ? { first: `${period}-01-01`, last: `${period}-12-31` } : period;
  const between = (first: string, last: string) => stats.bills.filter(bill => inPeriod(bill.day, { first, last }));
  const start = stats.bills[0]?.day ?? today;
  const first = span && span.first > start ? span.first : start;
  const last = span && span.last < today ? span.last : today;
  const bills = between(first, last);
  const known = bills.filter(bill => bill.cost !== null);
  const parking = stats.months.filter(row => (year || !period) && inPeriod(row.month, year)).reduce((total, row) => total + row.parkingCost, 0);
  const visits = stats.maintenance.filter(visit => inPeriod(visit.day, period));
  const priced = visits.filter(visit => visit.cost !== null);
  const service = priced.reduce((total, visit) => total + visit.cost!, 0);
  // 固定支出不受第一次补能的日期限制，提车那天就开始算
  const [from, to] = [span?.first ?? "0000-01-01", last];
  const entered = stats.fixedCosts?.costs ?? [];
  const fixed = (["battery", "insurance", "other"] as const)
    .map(kind => ({ name: KIND_NAMES[kind], tone: kind, cost: fixedTotal(entered.filter(cost => cost.kind === kind), from, to) }));
  const fixedCost = fixed.reduce((total, part) => total + part.cost, 0);
  const parts: CostReview["parts"] = [
    ...fixed,
    { name: "换电", tone: "swap", cost: sum(known.filter(bill => bill.kind === "swap")) },
    { name: "充电", tone: "charge", cost: sum(known.filter(bill => bill.kind === "charge")) },
    { name: "维保", tone: "service", cost: service },
    { name: "停车", tone: "parking", cost: parking },
  ];
  const total = known.length || priced.length || parking || fixedCost ? sum(known) + service + parking + fixedCost : null;
  // 维保和固定支出可能早于第一次补能，平均每月从最早的一笔支出算起
  const earliest = [...priced.map(visit => visit.day), fixedStart(entered, from, to) ?? first].reduce((a, b) => a < b ? a : b, first);
  const days = daysBetween(earliest, last);

  const { km, bills: meanwhile } = sinceFirstDrive(stats, first, last);
  const measurable = km >= MIN_KM && meanwhile.length > 0 && meanwhile.every(bill => bill.cost !== null);

  let change: CostReview["change"] = null;
  if (year) {
    const before = String(Number(year) - 1);
    const previous = between(`${before}-01-01`, before + last.slice(4));
    // 上一年一月之后才开始记录，或有费用缺失时，两期不能直接比较
    if (start <= `${before}-01-31` && sum(previous) > 0 && ![...bills, ...previous].some(bill => bill.cost === null)) {
      const difference = sum(bills) - sum(previous);
      change = { since: last === today ? "去年同期" : "上一年", difference, percent: difference / sum(previous) * 100 };
    }
  }
  return {
    total, parts: parts.filter(part => part.cost > 0), missing: bills.length - known.length, missingService: visits.length - priced.length,
    perHundredKm: measurable ? sum(meanwhile) / km * 100 : null,
    perMonth: total !== null && days >= 60 ? total / (days / 30.44) : null,
    highest: known.reduce<EnergyBill | null>((best, bill) => bill.cost! > (best?.cost ?? 0) ? bill : best, null),
    change,
  };
}
