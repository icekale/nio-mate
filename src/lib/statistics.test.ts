import assert from "node:assert/strict";
import test from "node:test";
import { costReview } from "./cost";
import {
  axisTicks, chargeText, combineStatistics, countedVehicles, driveSummary, groupPlaces, monthlyParking, nameVehicles, odometerGrowth, periodStatistics, periodTotal, recordedCharges, statisticsYears, type DayStatistics, type MonthStatistics,
} from "./statistics";

const month = (name: string, extra: Partial<MonthStatistics>): MonthStatistics => ({
  month: name, chargeCount: 0, chargeEnergyKwh: 0, chargeCost: 0, swapCount: 0, swapCost: 0, parkingCost: 0,
  driveCount: 0, driveDistanceKm: 0, driveMinutes: 0, driveEnergyKwh: 0, longestDriveKm: 0,
  odometerStartKm: null, odometerEndKm: null, ...extra,
});
const dayRow = (day: string, extra: Partial<DayStatistics>): DayStatistics => ({
  day, chargeCount: 0, chargeEnergyKwh: 0, swapCount: 0, energyCost: 0, driveCount: 0, driveDistanceKm: 0, driveMinutes: 0, driveEnergyKwh: 0,
  longestDriveKm: 0, ...extra,
});
const bill = (day: string, place: string | null, cost: number | null, kind: "swap" | "charge" = "swap") => ({ day, place, cost, kind });
const stats = {
  months: [
    month("2023-04", { swapCount: 3, swapCost: 270 }),
    month("2025-12", { swapCount: 1, swapCost: 80, odometerStartKm: 1000, odometerEndKm: 1100 }),
    month("2026-01", { swapCount: 2, swapCost: 160, odometerStartKm: 1100, odometerEndKm: 1500 }),
  ],
  days: [],
  bills: [
    ...["2023-04-02", "2023-04-09", "2023-04-20"].map(day => bill(day, "A", 90)),
    bill("2025-12-30", "B", 80), bill("2026-01-05", "B", 80), bill("2026-01-20", "B", 80),
  ],
  maintenance: [],
};

test("statistics cover every year or the twelve months of one year", () => {
  assert.deepEqual(statisticsYears(stats), ["2026", "2025", "2023"]);
  const all = periodStatistics(stats, null);
  assert.deepEqual(all.buckets.map(row => [row.label, row.swapCount]), [["2023", 3], ["2024", 0], ["2025", 1], ["2026", 2]]);
  assert.equal(all.total.swapCost, 510);
  assert.equal(all.total.odometerEndKm! - all.total.odometerStartKm!, 500);

  const year = periodStatistics(stats, "2026");
  assert.equal(year.buckets.length, 12);
  assert.deepEqual([year.buckets[0].label, year.buckets[0].swapCount, year.total.swapCount], ["1月", 2, 2]);
});

test("自选日期按长短分格，当天的停车费和综合电耗算得进来，按月付的停车费算不进来", () => {
  const some = {
    months: [month("2026-02", { parkingCost: 15, usedKwh: 9, usedKm: 40 }), month("2026-03", { parkingCost: 300, usedKwh: 6, usedKm: 40 })], bills: [], maintenance: [],
    days: [dayRow("2026-02-20", { parkingCost: 15, usedKwh: 9, usedKm: 40 }), dayRow("2026-03-02", { usedKwh: 6, usedKm: 40 })],
  };
  const shape = (first: string, last: string) => { const { by, buckets } = periodStatistics(some, { first, last }); return [by, buckets.length, buckets[0].label, buckets.at(-1)!.label]; };
  assert.deepEqual(shape("2026-02-10", "2026-03-05"), ["day", 24, "2/10", "3/5"]);
  assert.deepEqual(shape("2025-11-20", "2026-03-05"), ["month", 5, "2025 年 11 月", "2026 年 3 月"]);
  assert.deepEqual(shape("2023-11-20", "2026-03-05"), ["year", 4, "2023", "2026"]);
  // 首尾只算选中的那几天
  const { buckets, total } = periodStatistics(some, { first: "2026-01-01", last: "2026-03-01" });
  assert.deepEqual(buckets.map(row => [row.parkingCost, row.usedKm]), [[0, 0], [15, 40], [0, 0]]);
  assert.deepEqual([total.parkingCost, total.usedKwh, costReview(some, { first: "2026-01-01", last: "2026-03-01" }, "2026-03-05").total], [15, 9, 15]);
  assert.deepEqual([monthlyParking(some, { first: "2026-02-01", last: "2026-02-28" }), monthlyParking(some, { first: "2026-02-01", last: "2026-03-01" })], [false, true]);
});

test("整月的若干天和选月份、年份时是同一个数，按月付的停车费也算", () => {
  const some = {
    months: [month("2026-02", { parkingCost: 15, odometerStartKm: 100, odometerEndKm: 300 }), month("2026-03", { parkingCost: 300, odometerStartKm: 300, odometerEndKm: 340 })],
    bills: [], maintenance: [], days: [dayRow("2026-02-20", { parkingCost: 15 })],
  };
  const today = "2026-03-10", spring = { first: "2026-02-01", last: today };
  const { buckets, total } = periodStatistics(some, spring, today);
  assert.deepEqual([buckets.map(row => row.parkingCost), total.parkingCost, costReview(some, spring, today).total], [[15, 300], 315, 315]);
  assert.deepEqual([odometerGrowth([some], spring, today), odometerGrowth([some], { first: "2026-02-10", last: today }, today)], [240, null]);
  // 从月中开始的仍只算那几天
  assert.equal(periodStatistics(some, { first: "2026-02-10", last: today }, today).total.parkingCost, 15);
});

test("近几天的统计每天一格，只算这几天的记录，停车费不混进来", () => {
  const recent = {
    months: [month("2026-02", { driveCount: 9, driveDistanceKm: 900, parkingCost: 50 })], maintenance: [],
    days: [
      dayRow("2026-02-27", { driveCount: 1, driveDistanceKm: 500 }),
      dayRow("2026-02-28", { driveCount: 1, driveDistanceKm: 30, driveMinutes: 40, longestDriveKm: 30 }),
      dayRow("2026-03-02", { driveCount: 2, driveDistanceKm: 20, driveMinutes: 30, longestDriveKm: 12, swapCount: 1 }),
    ],
    bills: [bill("2026-02-27", "A", 500), bill("2026-03-02", "A", 80)],
  };
  const span = { first: "2026-02-28", last: "2026-03-02" };
  const { buckets, total } = periodStatistics(recent, span);
  assert.deepEqual(buckets.map(row => [row.label, row.driveDistanceKm, row.swapCost]), [["2/28", 30, 0], ["3/1", 0, 0], ["3/2", 20, 80]]);
  assert.deepEqual([total.driveCount, total.driveMinutes, total.longestDriveKm, total.swapCost], [3, 70, 30, 80]);
  assert.equal(costReview(recent, span, "2026-03-02").total, 80);
});

test("axis ticks are round and reach the largest value", () => {
  assert.deepEqual(axisTicks(39), [0, 10, 20, 30, 40]);
  assert.deepEqual(axisTicks(3), [0, 1, 2, 3]);
  assert.deepEqual(axisTicks(0), [0, 1]);
});

test("several cars add up, except for their odometers", () => {
  const day = dayRow("2026-01-05", { swapCount: 1, energyCost: 80 });
  const other = {
    months: [month("2026-01", { swapCount: 4, swapCost: 300, longestDriveKm: 90, odometerStartKm: 50_000, odometerEndKm: 50_200 })],
    days: [day],
    bills: [bill("2024-06-01", "C", 300)],
    maintenance: [],
  };
  const both = combineStatistics([{ ...stats, days: [day] }, other]);
  assert.deepEqual(both.months.map(row => [row.month, row.swapCount]), [["2023-04", 3], ["2025-12", 1], ["2026-01", 6]]);
  assert.equal(both.days.length, 1);
  assert.deepEqual([both.days[0].swapCount, both.days[0].energyCost], [2, 160]);
  assert.equal(both.bills[3].place, "C");
  assert.equal(periodTotal(both, "2026").odometerEndKm, null);
  assert.equal(odometerGrowth([stats, other], "2026"), 400 + 200);
  assert.equal(odometerGrowth([stats], "2023"), null);
  assert.equal(combineStatistics([stats]), stats);
});

test("cars with the same name stay distinguishable", () => {
  const car = (name: string | null) => ({ name, selected: false, statistics: stats });
  assert.deepEqual(nameVehicles([car("ES6"), car("ET5"), car("ES6"), car(null)]).map(row => row.name),
    ["ES6 · 1", "ET5", "ES6 · 2", "老伙伴"]);
});

test("a car that was left out is not counted, unless it is the one being looked at", () => {
  const cars = [{ id: 1, selected: true }, { id: 2, selected: false, leftOut: false }, { id: 3, selected: false, leftOut: true }];
  assert.deepEqual(countedVehicles(cars).map(car => car.id), [1, 2]);
  assert.deepEqual(countedVehicles([{ id: 3, selected: true, leftOut: true }]).map(car => car.id), [3]);
});

test("places count unknown costs apart from free visits", () => {
  const places = groupPlaces([bill("2026-01-01", "A", 0), bill("2026-01-02", "A", null, "charge"), bill("2026-01-03", null, 50)]);
  assert.deepEqual(places.map(row => [row.name, row.count, row.cost, row.missing]), [["A", 2, 0, 1], ["未记录地点", 1, 50, 0]]);
  // 推算的充电有花费和记录，不算次数
  const [home] = groupPlaces([bill("2026-01-01", "家", 12, "charge"), { ...bill("2026-01-02", "家", 20, "charge"), estimated: true }]);
  assert.deepEqual([home.count, home.cost, home.bills.length], [1, 32, 2]);
});

test("charges worked out from trips give an amount, not a number of times", () => {
  const row = { chargeCount: 200, chargeEstimatedCount: 0, chargeEnergyKwh: 10_600.1 };
  assert.deepEqual([chargeText(row), recordedCharges(row)], ["200 次", 200]);
  const estimated = { ...row, chargeEstimatedCount: 198 };
  assert.deepEqual([chargeText(estimated), recordedCharges(estimated)], ["约 10,600 kWh", 2]);
  assert.equal(chargeText({ ...row, chargeCount: 0, chargeEnergyKwh: 0 }), "");
});

test("the cost review compares equal periods and never treats unknown costs as zero", () => {
  const review = (bills: ReturnType<typeof bill>[], year: string | null = "2026") =>
    costReview({ months: [month("2026-02", { parkingCost: 20 })], days: [], bills, maintenance: [] }, year, "2026-06-30");
  const last = [bill("2025-01-10", "A", 100), bill("2025-06-30", "A", 100), bill("2025-07-01", "A", 500)];
  const current = [bill("2026-01-10", "A", 90), bill("2026-03-10", "B", 210, "charge")];

  const both = review([...last, ...current]);
  assert.equal(both.total, 320);
  assert.deepEqual(both.parts.map(part => [part.name, part.cost]), [["换电", 90], ["充电", 210], ["停车", 20]]);
  // 七月以后的去年账单不在同期内
  assert.deepEqual(both.change, { since: "去年同期", difference: 100, percent: 50 });
  assert.equal(both.highest?.place, "B");

  const unknown = review([...last, ...current, bill("2026-05-01", "C", null, "charge")]);
  assert.deepEqual([unknown.total, unknown.missing, unknown.change], [320, 1, null]);
  assert.equal(review([bill("2025-05-01", "A", 100), ...current]).change, null);
  assert.equal(costReview({ months: [], days: [], bills: [bill("2026-05-01", "C", null)], maintenance: [] }, "2026", "2026-06-30").total, null);
});

test("只有知道费用的维保计入成本，并说明还有几次不知道", () => {
  const visit = (day: string, cost: number | null) => ({ orderNo: day, day, items: ["保养"], shop: null, status: "服务已完成", finished: true, cost });
  const stats = { months: [], days: [], bills: [bill("2026-01-10", "A", 100)], maintenance: [visit("2026-03-01", 900), visit("2026-02-01", null), visit("2025-05-01", 50)] };
  const review = costReview(stats, "2026", "2026-06-30");
  assert.deepEqual(review.parts.map(part => [part.name, part.cost]), [["换电", 100], ["维保", 900]]);
  assert.deepEqual([review.total, review.missing, review.missingService], [1000, 0, 1]);
  assert.equal(costReview({ ...stats, bills: [], maintenance: [visit("2026-02-01", null)] }, "2026", "2026-06-30").total, null);
  // 早于第一次补能的免费维保不拉低平均每月
  const monthly = (maintenance: ReturnType<typeof visit>[]) => costReview({ ...stats, maintenance }, null, "2026-06-30").perMonth;
  assert.equal(monthly([visit("2023-04-13", 0)]), monthly([]));
});

test("the cost per distance starts with the first recorded trip", () => {
  const day = (name: string, km: number) => dayRow(name, { driveCount: 1, driveDistanceKm: km });
  const review = (km: number, cost: number | null) => costReview({
    months: [], days: [day("2026-03-01", km), day("2026-03-02", km)],
    bills: [bill("2026-01-10", "A", 900), bill("2026-03-02", "A", cost)],
    maintenance: [],
  }, "2026", "2026-06-30").perHundredKm;
  assert.equal(review(400, 80), 10);
  assert.equal(review(100, 80), null);
  assert.equal(review(400, null), null);
});

test("the drive summary counts every day since the first drive", () => {
  const car = (first: string, distances: number[]) => ({ ...stats, days: [dayRow("2026-01-01", { swapCount: 1 }),
    dayRow(first, { driveCount: distances.length, driveDistanceKm: distances.reduce((sum, km) => sum + km, 0), driveDistancesKm: distances })] });
  const cars = [car("2026-02-01", [5, 7, 388]), car("2026-03-02", [9, 51])];
  assert.deepEqual(driveSummary(cars, null, "2026-03-12"), { typicalKm: 9, longestKm: 388, perDayKm: 460 / 40, perYearKm: 460 / 40 * 365 });
  assert.equal(driveSummary([cars[1]], null, "2026-03-12")?.perYearKm, null);
  assert.deepEqual(driveSummary([cars[0]], "2026", "2026-03-12"), { typicalKm: 7, longestKm: 388, perDayKm: 10, perYearKm: 3650 });
  assert.equal(driveSummary(cars, { first: "2026-03-06", last: "2026-03-12" }, "2026-03-12"), null);
  // 换车：旧车开了 300 天，新车接着开 65 天，合计还是一年的里程
  const replaced = [car("2025-01-01", [30_000]), car("2025-10-28", [6_500])];
  assert.equal(driveSummary(replaced, null, "2025-12-31")?.perYearKm, 36_500);
});

test("换电省下的钱跟着所选时间算，几辆车时相加，旧版服务器没有时为 0", () => {
  const car = (saved: number) => ({ ...stats, months: [month("2025-12", { swapSaved: saved }), month("2026-01", { swapSaved: 100 })],
    days: [dayRow("2025-12-30", { swapSaved: saved }), dayRow("2026-01-05", { swapSaved: 100 })] });
  const both = combineStatistics([car(90), car(50), stats]);
  assert.equal(periodStatistics(both, null).total.swapSaved, 340);
  assert.equal(periodStatistics(both, "2025").total.swapSaved, 140);
  assert.equal(periodTotal(both, { first: "2026-01-01", last: "2026-01-07" }).swapSaved, 200);
  assert.equal(periodStatistics(stats, null).total.swapSaved, 0);
});
