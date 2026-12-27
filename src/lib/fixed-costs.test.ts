import assert from "node:assert/strict";
import test from "node:test";
import { costReview } from "./cost";
import { fixedCostBetween, fixedPerKm, type FixedCost, type FixedCosts } from "./fixed-costs";
import { combineStatistics, periodStatistics, statisticsYears, type MonthStatistics } from "./statistics";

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
