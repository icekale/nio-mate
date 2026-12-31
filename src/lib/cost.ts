import { modelCode } from "./car-plan";
import { fixedStart, fixedTotal, KIND_NAMES, type FixedCost } from "./fixed-costs";
import { inPeriod, leftOutCharges, pricedSince, shiftDay, unpricedCharges, type EnergyBill, type Period, type VehicleEntry, type VehicleStatistics } from "./statistics";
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
  /** 合计里按行程和围栏电价推算的充电次数 */
  estimated: number;
  /** 期间没有费用的维保次数，同样未计入 */
  missingService: number;
  perMonth: number | null;
  /** 从最后一次不知道费用的补能以后的第一次行程算起；里程太短时一两次补能就会左右结果，不显示 */
  perHundredKm: number | null;
  /** `perHundredKm` 从哪天的行程算起 */
  drivenFrom: string | null;
  highest: EnergyBill | null;
  /** 与等长的上一期相比；任一期不完整时为 null */
  change: { since: string; difference: number; percent: number } | null;
}

/** first–last 里从第一次行程那天起的里程和补能：更早的补能没有对应的里程。
 *  还不知道每次充电时的行程不算，算出来会偏低。`missing` 是没有费用的补能次数。
 *  `unlisted` 时也算只有每天里程的日子，那时的充电没有记录；中间的行程还没读完时先不算，免得缺一段；
 *  车主选了不算推算的充电时也不缩短里程，只说明有几次没有算 */
function sinceFirstDrive(stats: VehicleStatistics, first: string, last: string, unlisted = false) {
  const priced = (unlisted && stats.leftOut?.since) || pricedSince(stats) || "";
  const whole = unlisted && !stats.days.some(row => row.driveCount && row.day < priced);
  const driven = stats.days.filter(row => row.day >= first && row.day <= last && (row.driveCount ? row.day >= priced : whole && row.driveUnlistedKm));
  const from = driven[0]?.day ?? null;
  const bills = from === null ? [] : stats.bills.filter(bill => bill.day >= from && bill.day <= last);
  return {
    from, driven, bills, km: driven.reduce((sum, row) => sum + row.driveDistanceKm, 0),
    missing: from === null ? 0 : unpricedCharges(stats, { first: from, last }) + bills.filter(bill => bill.kind === "swap" && bill.cost === null).length,
  };
}

/** 每款车默认对比的同级油车和它的油耗（升/百公里），由美国环保署的综合油耗（mpg）换算，
 *  数据取自 fueleconomy.gov：X7、X5、X6、7 系、3 系为 2026 款，X3、GLC Coupe、A4 allroad 为 2025 款 */
const PETROL_CARS: Record<string, { name: string; liters: number }> = {
  ES9: { name: "宝马 X7 xDrive40i", liters: 10.2 },
  ES8: { name: "宝马 X7 xDrive40i", liters: 10.2 },
  ES7: { name: "宝马 X5 xDrive40i", liters: 9.4 },
  ES6: { name: "宝马 X3 xDrive30i", liters: 8.1 },
  EC7: { name: "宝马 X6 xDrive40i", liters: 10.2 },
  EC6: { name: "奔驰 GLC 300 Coupe", liters: 9 },
  ET9: { name: "宝马 760i xDrive", liters: 11.8 },
  ET7: { name: "宝马 740i xDrive", liters: 8.7 },
  ET5T: { name: "奥迪 A4 allroad", liters: 9 },
  ET5: { name: "宝马 330i xDrive", liters: 8.1 },
};

/** 这辆车默认对比的油车；不认识的车型没有 */
export const petrolCar = (vehicle: Pick<VehicleEntry, "name" | "model">) =>
  PETROL_CARS[modelCode({ name: vehicle.name, model: vehicle.model ?? undefined }) ?? ""];

/** 当天每升多少元：填写过就一直用填的，否则按省份当天的油价。没有油价时为 null */
export function petrolPrice({ fixedCosts, fuelPrice }: VehicleStatistics, day: string): number | null {
  const prices = fuelPrice?.prices ?? [];
  return fixedCosts?.fuel?.pricePerLiter ?? prices.filter(row => row.from <= day).at(-1)?.price ?? prices[0]?.price ?? null;
}

export interface FuelSavings {
  /** 几辆车时为最早的一天 */
  from: string;
  km: number;
  /** `km` 里只有每天的里程、那时的充电没有记录的部分 */
  unlistedKm: number;
  /** 同样里程开油车的油费 */
  fuel: number;
  /** 同一段时间实际的补能花费 */
  energy: number;
  /** 没有费用记录、因而没有算进 `energy` 的补能次数 */
  missing: number;
  /** 车主选了不算进统计的推算充电次数，同样没有算进 `energy` */
  leftOut: number;
  /** 同一段时间的电池租金，没有从省下的钱里扣 */
  rent: number;
  cars: Array<{ name: string; km: number }>;
  /** 这段时间开过、但不知道油耗或油价，因而没有算进来的车 */
  left: string[];
  /** 里程够长，一两次补能不会左右结果 */
  steady: boolean;
}

/** 与同级油车相比；没有油耗、油价或行程的车不算，都没有时为 null */
export function fuelSavings(all: Array<Omit<VehicleEntry, "selected">>, period: Period, today = shanghaiToday()): FuelSavings | null {
  const span = typeof period === "string" ? { first: `${period}-01-01`, last: `${period}-12-31` } : period ?? { first: "", last: today };
  const last = span.last < today ? span.last : today;
  const left: string[] = [];
  const cars = all.flatMap(vehicle => {
    const stats = vehicle.statistics;
    const { fuel, costs } = stats.fixedCosts ?? {};
    const liters = fuel?.litersPer100Km ?? petrolCar(vehicle)?.liters;
    const { from, km, bills, driven, missing } = sinceFirstDrive(stats, span.first, last, true);
    if (from === null || !km) return [];
    if (!liters || petrolPrice(stats, last) === null) {
      left.push(vehicle.name);
      return [];
    }
    return [{
      name: vehicle.name, from, km, missing, leftOut: leftOutCharges(stats, { first: from, last }),
      unlistedKm: driven.reduce((total, row) => total + (row.driveUnlistedKm ?? 0), 0), energy: sum(bills),
      fuel: driven.reduce((total, row) => total + row.driveDistanceKm / 100 * liters * petrolPrice(stats, row.day)!, 0),
      rent: fixedTotal((costs ?? []).filter(cost => cost.kind === "battery"), from, last),
    }];
  });
  if (!cars.length) return null;
  const total = (pick: (car: typeof cars[number]) => number) => cars.reduce((sum, car) => sum + pick(car), 0);
  const km = total(car => car.km);
  return {
    from: cars.map(car => car.from).reduce((a, b) => a < b ? a : b), km, unlistedKm: total(car => car.unlistedKm), cars: cars.map(({ name, km }) => ({ name, km })), left, steady: km >= MIN_KM * cars.length,
    fuel: total(car => car.fuel), energy: total(car => car.energy), missing: total(car => car.missing), leftOut: total(car => car.leftOut), rent: total(car => car.rent),
  };
}

/** 一年（`2026`）、连续若干天或全部时间（null）的支出，固定支出按天分摊到今天；若干天的支出里没有按月付的停车费 */
export function costReview(stats: VehicleStatistics, period: Period, today = shanghaiToday()): CostReview {
  const year = typeof period === "string" ? period : null;
  const span = typeof period === "string" ? { first: `${period}-01-01`, last: `${period}-12-31` } : period;
  const between = (first: string, last: string) => stats.bills.filter(bill => inPeriod(bill.day, { first, last }));
  const start = stats.bills[0]?.day ?? today;
  const first = span && span.first > start ? span.first : start;
  const last = span && span.last < today ? span.last : today;
  const bills = between(first, last);
  const known = bills.filter(bill => bill.cost !== null);
  const parking = period && typeof period !== "string"
    ? stats.days.filter(row => inPeriod(row.day, period)).reduce((total, row) => total + (row.parkingCost ?? 0), 0)
    : stats.months.filter(row => inPeriod(row.month, period)).reduce((total, row) => total + row.parkingCost, 0);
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
  // 维保和固定支出可能早于第一次补能，平均每月从最早的一笔支出算起；没花钱的维保不算支出
  const earliest = [...priced.filter(visit => visit.cost! > 0).map(visit => visit.day), fixedStart(entered, from, to) ?? first].reduce((a, b) => a < b ? a : b, first);
  const days = daysBetween(earliest, last);

  // 有费用不知道时会偏低，所以从那之后算起
  const unknown = bills.filter(bill => bill.cost === null).at(-1);
  const { from: drivenFrom, km, bills: meanwhile, missing } = sinceFirstDrive(stats, unknown ? shiftDay(unknown.day, 1) : first, last);
  const measurable = km >= MIN_KM && !missing && meanwhile.length > 0;

  let change: CostReview["change"] = null;
  if (year) {
    const before = String(Number(year) - 1);
    const previous = between(`${before}-01-01`, before + last.slice(4));
    const charged = [...bills, ...previous].some(bill => bill.kind === "charge")
      || stats.months.some(row => row.chargeEstimatedCount && [year, before].includes(row.month.slice(0, 4)));
    // 上一年一月之后才知道每次充电，或有费用缺失时，两期不能直接比较
    if ((charged ? pricedSince(stats) ?? start : start) <= `${before}-01-31` && sum(previous) > 0 && ![...bills, ...previous].some(bill => bill.cost === null)
      && !leftOutCharges(stats, { first: `${before}-01-01`, last })) {
      const difference = sum(bills) - sum(previous);
      change = { since: last === today ? "去年同期" : "上一年", difference, percent: difference / sum(previous) * 100 };
    }
  }
  return {
    total, parts: parts.filter(part => part.cost > 0), estimated: known.filter(bill => bill.estimated).length, missingService: visits.length - priced.length,
    missing: bills.filter(bill => bill.kind === "swap" && bill.cost === null).length + unpricedCharges(stats, { first, last }),
    drivenFrom,
    perHundredKm: measurable ? sum(meanwhile) / km * 100 : null,
    perMonth: total !== null && days >= 60 ? total / (days / 30.44) : null,
    highest: known.reduce<EnergyBill | null>((best, bill) => bill.cost! > (best?.cost ?? 0) ? bill : best, null),
    change,
  };
}
