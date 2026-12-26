import assert from "node:assert/strict";
import test from "node:test";
import {
  axisTicks, combineStatistics, nameVehicles, odometerGrowth, periodStatistics, periodTotal, statisticsYears, type MonthStatistics,
} from "./statistics";

const month = (name: string, extra: Partial<MonthStatistics>): MonthStatistics => ({
  month: name, chargeCount: 0, chargeEnergyKwh: 0, chargeCost: 0, swapCount: 0, swapCost: 0, parkingCost: 0,
  driveCount: 0, driveDistanceKm: 0, driveMinutes: 0, driveEnergyKwh: 0, longestDriveKm: 0,
  odometerStartKm: null, odometerEndKm: null, ...extra,
});
const stats = {
  months: [
    month("2023-04", { swapCount: 3, swapCost: 270 }),
    month("2025-12", { swapCount: 1, swapCost: 80, odometerStartKm: 1000, odometerEndKm: 1100 }),
    month("2026-01", { swapCount: 2, swapCost: 160, odometerStartKm: 1100, odometerEndKm: 1500 }),
  ],
  days: [],
  stations: [
    { month: "2023-04", name: "A", count: 3, cost: 270 },
    { month: "2025-12", name: "B", count: 1, cost: 80 },
    { month: "2026-01", name: "B", count: 2, cost: 160 },
    { month: "2026-01", name: "A", count: 1, cost: 0 },
  ],
};

test("statistics cover every year or the twelve months of one year", () => {
  assert.deepEqual(statisticsYears(stats), ["2026", "2025", "2023"]);
  const all = periodStatistics(stats, null);
  assert.deepEqual(all.buckets.map(row => [row.label, row.swapCount]), [["2023", 3], ["2024", 0], ["2025", 1], ["2026", 2]]);
  assert.equal(all.total.swapCost, 510);
  assert.equal(all.total.odometerEndKm! - all.total.odometerStartKm!, 500);
  assert.deepEqual(all.stations.map(row => [row.name, row.count]), [["A", 4], ["B", 3]]);

  const year = periodStatistics(stats, "2026");
  assert.equal(year.buckets.length, 12);
  assert.deepEqual([year.buckets[0].label, year.buckets[0].swapCount, year.total.swapCount], ["1月", 2, 2]);
  assert.deepEqual(year.stations.map(row => row.name), ["B", "A"]);
});

test("axis ticks are round and reach the largest value", () => {
  assert.deepEqual(axisTicks(39), [0, 10, 20, 30, 40]);
  assert.deepEqual(axisTicks(3), [0, 1, 2, 3]);
  assert.deepEqual(axisTicks(0), [0, 1]);
});

test("several cars add up, except for their odometers", () => {
  const day = { day: "2026-01-05", chargeCount: 0, swapCount: 1, energyCost: 80, driveCount: 0, driveDistanceKm: 0 };
  const other = {
    months: [month("2026-01", { swapCount: 4, swapCost: 300, longestDriveKm: 90, odometerStartKm: 50_000, odometerEndKm: 50_200 })],
    days: [day],
    stations: [{ month: "2026-01", name: "B", count: 4, cost: 300 }],
  };
  const both = combineStatistics([{ ...stats, days: [day] }, other]);
  assert.deepEqual(both.months.map(row => [row.month, row.swapCount]), [["2023-04", 3], ["2025-12", 1], ["2026-01", 6]]);
  assert.deepEqual(both.days, [{ ...day, swapCount: 2, energyCost: 160 }]);
  assert.equal(periodStatistics(both, "2026").stations[0].count, 6);
  assert.equal(periodTotal(both, "2026").odometerEndKm, null);
  assert.equal(odometerGrowth([stats, other], "2026"), 400 + 200);
  assert.equal(odometerGrowth([stats], "2023"), null);
  assert.equal(combineStatistics([stats]), stats);
});

test("cars with the same name stay distinguishable", () => {
  const car = (name: string | null) => ({ name, selected: false, statistics: stats });
  assert.deepEqual(nameVehicles([car("ES6"), car("ET5"), car("ES6"), car(null)]).map(row => row.name),
    ["ES6 · 1", "ET5", "ES6 · 2", "其他车辆"]);
});
