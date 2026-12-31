import assert from "node:assert/strict";
import test from "node:test";
import { costReview, fuelSavings } from "./cost";
import { fixedCostBetween, fixedPerKm, rentRuns, type FixedCost, type FixedCosts } from "./fixed-costs";
import { combineStatistics, periodStatistics, statisticsYears, type DayStatistics, type MonthStatistics, type VehicleStatistics } from "./statistics";

const cost = (extra: Partial<FixedCost>): FixedCost => ({ kind: "battery", name: "", amount: 700, per: "month", from: "2024-03-15", to: null, ...extra });
const month = (name: string, odometerEndKm: number | null) => ({
  month: name, chargeCount: 0, chargeEnergyKwh: 0, chargeCost: 0, swapCount: 0, swapCost: 0, parkingCost: 0, driveCount: 0, driveDistanceKm: 0,
  driveMinutes: 0, driveEnergyKwh: 0, longestDriveKm: 0, odometerStartKm: odometerEndKm, odometerEndKm,
}) as MonthStatistics;
const car = (km: number | null, fixedCosts?: FixedCosts) => ({ months: [month("2026-06", km)], days: [], bills: [], maintenance: [], fixedCosts });
const near = (value: number, expected: number) => assert.ok(Math.abs(value - expected) < 0.005, `${value} ≠ ${expected}`);

test("固定支出按天分摊，整月、整年和整段正好是填写的金额", () => {
  const rent = cost({ to: "2024-06-10" });
  near(fixedCostBetween(rent, "2024-04-01", "2024-04-30"), 700);
  near(fixedCostBetween(rent, "2024-01-01", "2024-12-31"), 700 * (17 / 31 + 1 + 1 + 10 / 30));

  // 跨过 2 月 29 日的一年也是 6000
  const insurance = cost({ kind: "insurance", amount: 6000, per: "year", from: "2023-08-20" });
  near(fixedCostBetween(insurance, "2023-08-20", "2024-08-19"), 6000);
  near(fixedCostBetween(insurance, "2024-08-20", "2026-08-19"), 12_000);
  near(fixedCostBetween({ ...insurance, to: "2023-08-29" }, "2023-01-01", "2026-12-31"), 6000 * 10 / 366);

  const upgrade = cost({ kind: "other", amount: 900, per: "once", from: "2025-09-17", to: "2025-10-16" });
  near(fixedCostBetween(upgrade, "2025-10-01", "2025-10-31"), 900 * 16 / 30);
  assert.equal(fixedCostBetween({ ...upgrade, to: null }, "2025-09-17", "2025-09-17"), 900);
  assert.equal(fixedCostBetween({ ...upgrade, to: null }, "2025-09-18", "2025-12-31"), 0);
});

test("蔚来的租金账单按账期分摊，金额相同的几期合成一行", () => {
  const bill = (from: string, to: string, kind: FixedCost["bill"], amount = 1068) => cost({ per: "once", from, to, amount, bill: kind });
  const bills = [bill("2026-05-06", "2026-06-02", "billed", 982.45), bill("2026-08-02", "2026-09-01", "billed"), bill("2026-09-02", "2026-10-01", "billed"),
    bill("2026-10-02", "2026-11-01", "wallet"), bill("2026-11-02", "2026-12-01", "expected")];
  assert.deepEqual(rentRuns([cost({}), ...bills]).map(run => [run.from, run.to, run.amount, run.periods, run.bill]), [
    ["2026-11-02", "2026-12-01", 1068, 1, "expected"], ["2026-10-02", "2026-11-01", 1068, 1, "wallet"],
    ["2026-08-02", "2026-10-01", 1068, 2, "billed"], ["2026-05-06", "2026-06-02", 982.45, 1, "billed"]]);
  near(fixedCostBetween(bills[2], "2026-09-01", "2026-09-30"), 1068 * 29 / 30);
});

test("成本回顾计入固定支出，只算到今天，几辆车可以合计", () => {
  const one = car(10_000, { pickedUp: "2026-01-01", costs: [cost({ from: "2026-01-01" }), cost({ kind: "insurance", per: "year", amount: 3650, from: "2026-01-01" })] });
  const year = costReview(one, "2026", "2026-06-30");
  assert.deepEqual(year.parts.map(part => [part.name, Math.round(part.cost)]), [["电池租金", 4200], ["保险", 1810]]);
  assert.equal(Math.round(year.total!), 6010);
  assert.equal(Math.round(year.perMonth!), Math.round(6010 / (181 / 30.44)));
  assert.equal(Math.round(costReview(one, { first: "2026-06-24", last: "2026-06-30" }, "2026-06-30").total!), Math.round(700 * 7 / 30 + 70));

  const both = combineStatistics([one, car(2000, { pickedUp: null, costs: [cost({ from: "2025-12-01", to: "2025-12-31" })] })]);
  assert.equal(Math.round(costReview(both, null, "2026-06-30").total!), 6710);
  // 只有固定支出的年份也能选到
  assert.deepEqual([statisticsYears(both), statisticsYears(both, "2026-06-30")], [["2026"], ["2026", "2025"]]);
  assert.deepEqual(periodStatistics(both, null, "2026-06-30").buckets.map(row => [row.label, Math.round(row.fixedCost)]), [["2025", 700], ["2026", 6010]]);
  assert.equal(costReview(car(10_000), "2026", "2026-06-30").total, null);
});

test("每公里固定支出从提车算起，后来才开始填的项目会指出来", () => {
  const costs = [cost({ from: "2025-07-01" }), cost({ kind: "insurance", per: "year", amount: 3650, from: "2026-01-01" })];
  const result = fixedPerKm([car(10_000, { pickedUp: "2025-07-01", costs }), car(8000), car(null, { pickedUp: "2025-07-01", costs })], "2026-06-30")!;
  near(result.perKm, (700 * 12 + 1810) / 10_000);
  assert.deepEqual([result.km, result.cars, result.late], [10_000, 1, [{ kind: "insurance", from: "2026-01-01" }]]);
  assert.equal(fixedPerKm([car(10_000, { pickedUp: null, costs })], "2026-06-30"), null);
});

test("省下的油费只比较有行程记录之后的里程和补能，没填的按车型和当天的油价算", () => {
  const trip = (day: string, driveDistanceKm: number) => ({ day, driveCount: 1, driveDistanceKm }) as DayStatistics;
  const bill = (day: string, price: number | null) => ({ day, kind: "charge", place: null, cost: price }) as const;
  const fuel = { litersPer100Km: 8, pricePerLiter: 7.5, province: null };
  const entry = (statistics: VehicleStatistics, name = "示例") => ({ name, statistics });
  const one = {
    ...car(10_000, { pickedUp: null, costs: [cost({ from: "2026-01-01" })], fuel }),
    days: [trip("2026-06-10", 200), trip("2026-06-20", 400)],
    // 第一次行程之前的补能没有对应的里程
    bills: [bill("2026-06-01", 90), bill("2026-06-10", 30), bill("2026-06-21", 70), bill("2026-06-25", null)],
  };
  const all = fuelSavings([entry(one)], null, "2026-06-30")!;
  assert.deepEqual([all.from, all.km, Math.round(all.fuel), all.energy, all.missing, all.steady], ["2026-06-10", 600, 360, 100, 1, true]);
  near(all.rent, 700 * 21 / 30);
  const week = fuelSavings([entry(one)], { first: "2026-06-18", last: "2026-06-24" }, "2026-06-30")!;
  assert.deepEqual([week.from, week.km, Math.round(week.fuel), week.energy, week.steady], ["2026-06-20", 400, 240, 70, false]);

  const other = { ...one, fixedCosts: { ...one.fixedCosts!, costs: [], fuel: { ...fuel, litersPer100Km: 10 } } };
  const both = fuelSavings([one, other, { ...one, fixedCosts: { ...one.fixedCosts!, fuel: null } }].map(stats => entry(stats)), null, "2026-06-30")!;
  assert.deepEqual([both.cars.length, both.km, Math.round(both.fuel), both.energy, both.steady, both.left], [2, 1200, 810, 200, true, ["示例"]]);
  assert.equal(fuelSavings([entry(car(10_000, { pickedUp: null, costs: [], fuel }))], null, "2026-06-30"), null);

  // 什么都没填：ET7 按默认油车的 8.7 升，6 月 15 日起油价涨到 8 元
  const prices = [{ from: "2026-06-01", price: 7 }, { from: "2026-06-15", price: 8 }];
  const auto = { ...one, fixedCosts: { pickedUp: null, costs: [] }, fuelPrice: { province: "示例", provinces: ["示例"], prices } };
  near(fuelSavings([entry(auto, "我的ET7")], null, "2026-06-30")!.fuel, 8.7 * (2 * 7 + 4 * 8));
});

test("以前的行程没有对应的充电记录，不算进省下的油费和每公里补能花费", () => {
  const trip = (day: string, driveDistanceKm: number) => ({ day, driveCount: 1, driveDistanceKm }) as DayStatistics;
  const stats: VehicleStatistics = {
    ...car(10_000, { pickedUp: null, costs: [], fuel: { litersPer100Km: 8, pricePerLiter: 7.5, province: null } }),
    recordedSince: "2026-06-09",
    days: [trip("2025-01-02", 9000), trip("2026-06-10", 200), trip("2026-06-20", 400)],
    bills: [["2025-01-03", "swap", 90], ["2026-06-10", "charge", 30], ["2026-06-21", "charge", 90]]
      .map(([day, kind, price]) => ({ day, kind, place: null, cost: price }) as VehicleStatistics["bills"][number]),
  };
  const savings = fuelSavings([{ name: "示例", statistics: stats }], null, "2026-06-30")!;
  assert.deepEqual([savings.from, savings.km, savings.energy], ["2026-06-10", 600, 120]);
  const review = costReview(stats, "2026", "2026-06-30");
  assert.equal(review.perHundredKm, 20);
  assert.equal(review.change, null, "去年的充电没有记录，不能说比去年多花");

  // 推算的充电有了花费：从知道每次充电那天算起，仍不知道的一次之后才算每公里花费
  const charge = (day: string, cost: number | null) => ({ day, kind: "charge" as const, place: null, cost, estimated: true });
  const earlier: VehicleStatistics = {
    ...stats, chargesSince: "2025-01-01", bills: [charge("2025-01-02", 900), charge("2025-02-01", null), ...stats.bills.slice(1)],
    days: [{ ...stats.days[0], chargeEstimatedCount: 1 }, { ...trip("2025-02-01", 50), chargeEstimatedCount: 1 }, ...stats.days.slice(1)],
    months: [{ month: "2025-01", chargeEstimatedCount: 1 }, { month: "2025-02", chargeEstimatedCount: 1 }] as VehicleStatistics["months"],
  };
  const all = fuelSavings([{ name: "示例", statistics: earlier }], null, "2026-06-30")!;
  assert.deepEqual([all.from, all.km, all.energy, all.missing], ["2025-01-02", 9650, 1020, 1]);
  const whole = costReview(earlier, null, "2026-06-30");
  // 有推算的充电没有算进来时，只剩换电，不和去年比较
  const swap = (day: string, cost: number) => ({ day, kind: "swap" as const, place: null, cost });
  const swapsOnly: VehicleStatistics = { ...stats, bills: [swap("2025-01-03", 90), swap("2026-01-03", 50)] };
  assert.equal(costReview(swapsOnly, "2026", "2026-06-30").change?.difference, -40);
  assert.equal(costReview({ ...swapsOnly, leftOut: { since: "2025-01-01", days: ["2025-03-01"] } }, "2026", "2026-06-30").change, null);
  assert.deepEqual([whole.drivenFrom, whole.perHundredKm, whole.missing, whole.estimated], ["2026-06-10", 20, 1, 1]);
});

test("只有每天里程的日子也算省下的油费，和行驶里程对得上", () => {
  const fuel = { litersPer100Km: 10, pricePerLiter: 8, province: null };
  const row = (day: string, driveCount: number, driveDistanceKm: number) =>
    ({ day, driveCount, driveDistanceKm, driveUnlistedKm: driveCount ? 0 : driveDistanceKm }) as DayStatistics;
  const older: VehicleStatistics = {
    ...car(null, { pickedUp: null, costs: [], fuel }), recordedSince: "2026-06-01", chargesSince: "2024-01-01",
    days: [row("2023-05-01", 0, 3000), row("2024-01-01", 1, 500), row("2026-06-10", 1, 200)],
    bills: [["2023-04-01", 70], ["2023-06-01", 50], ["2024-02-01", 30]].map(([day, cost]) => ({ day: String(day), kind: "swap", place: null, cost: Number(cost) })),
  };
  const newer = { ...older, chargesSince: "2026-03-14", days: [row("2026-03-14", 1, 1000)], bills: [] };
  const entries = [{ name: "ET7", statistics: older }, { name: "ES8", statistics: newer }];
  const both = fuelSavings(entries, null, "2026-06-30")!;
  assert.deepEqual([both.from, both.km, both.unlistedKm, both.fuel, both.energy, both.cars, both.left],
    ["2023-05-01", 4700, 3000, 3760, 80, [{ name: "ET7", km: 3700 }, { name: "ES8", km: 1000 }], []]);
  assert.equal(both.km, combineStatistics([older, newer]).days.reduce((sum, day) => sum + day.driveDistanceKm, 0));
  assert.equal(fuelSavings(entries, "2023", "2026-06-30")!.km, 3000);
  // 每公里补能花费仍不算：那时的充电没有记录
  assert.equal(costReview(older, null, "2026-06-30").drivenFrom, "2024-01-01");

  // 选了不算推算的充电：里程不变，说明有几次没有算
  const recorded = { ...newer, chargesSince: "2026-06-01", leftOut: { since: "2026-03-14", days: ["2026-03-14", "2026-04-02"] } };
  const without = fuelSavings([entries[0], { name: "ES8", statistics: recorded }], null, "2026-06-30")!;
  assert.deepEqual([without.km, without.leftOut, both.leftOut], [4700, 2, 0]);
  assert.deepEqual(combineStatistics([older, recorded]).leftOut, recorded.leftOut);

  // 中间的行程还没读完，先不算更早的
  const reading = fuelSavings([{ name: "ET7", statistics: { ...older, chargesSince: "2026-06-01" } }], null, "2026-06-30")!;
  assert.deepEqual([reading.from, reading.km, reading.unlistedKm], ["2026-06-10", 200, 0]);
});
