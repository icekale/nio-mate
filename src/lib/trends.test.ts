import assert from "node:assert/strict";
import test from "node:test";
import type { DayStatistics, MonthStatistics, VehicleStatistics } from "./statistics";
import { trendsOf } from "./trends";

const day = (day: string, extra: Partial<DayStatistics>): DayStatistics => ({
  day, chargeCount: 0, chargeEnergyKwh: 0, swapCount: 0, energyCost: 0, driveCount: 0, driveDistanceKm: 0, driveMinutes: 0, driveEnergyKwh: 0, longestDriveKm: 0, ...extra,
});
const month = (month: string, extra: Partial<MonthStatistics>): MonthStatistics => ({
  month, chargeCount: 0, chargeEnergyKwh: 0, chargeCost: 0, swapCount: 0, swapCost: 0, parkingCost: 0, driveCount: 0, driveDistanceKm: 0, driveMinutes: 0,
  driveEnergyKwh: 0, longestDriveKm: 0, odometerStartKm: null, odometerEndKm: null, ...extra,
});
const bill = (day: string, kind: "swap" | "charge", cost: number | null) => ({ day, kind, place: null, cost });
const stats: VehicleStatistics = {
  days: [
    day("2025-03-01", { driveDistanceKm: 20, driveCount: 1 }),
    day("2026-02-10", { driveDistanceKm: 300, driveCount: 2 }),
    day("2026-03-05", { driveDistanceKm: 100, driveCount: 1 }),
    // 去年这时本月还没过完，之后的不算同期
    day("2026-03-25", { driveDistanceKm: 900, driveCount: 3 }),
    day("2027-02-08", { driveDistanceKm: 200, driveCount: 2, chargeCount: 2, chargeEstimatedCount: 2, chargeEnergyKwh: 90 }),
    day("2027-03-08", { driveDistanceKm: 4, driveCount: 1, driveEnergyKwh: 3, driveMeasuredKm: 4 }),
    day("2027-03-09", { driveDistanceKm: 50, driveCount: 2, driveEnergyKwh: 9, driveMeasuredKm: 45, swapCount: 1, chargeCount: 1, energyCost: 80 }),
  ],
  months: [month("2026-02", { usedKm: 300, usedKwh: 60 }), month("2027-02", { usedKm: 200, usedKwh: 50 }), month("2027-03", {})],
  bills: [bill("2026-02-10", "swap", 90), bill("2027-03-09", "swap", 80), bill("2027-03-09", "charge", null)], maintenance: [],
};

test("近 12 个月逐月和去年同月比，本月只比到同一天", () => {
  const year = trendsOf(stats, "12", "2027-03-10");
  assert.equal(year.buckets.length, 12);
  assert.deepEqual([year.buckets[0].label, year.buckets[11].label], ["2026 年 4 月", "2027 年 3 月"]);
  const [february, march] = year.buckets.slice(-2);
  assert.deepEqual([february.km, february.before, february.per100], [200, 300, 25]);
  assert.deepEqual([march.km, march.before, march.per100], [54, 100, null], "本月的月报还没出");
  assert.deepEqual([year.km, year.before], [254, 400]);
  assert.deepEqual([year.charges, year.chargeKwh, year.estimated, year.cost, year.unpriced], [1, 90, 2, 80, 3]);
  // 那时还没有从头记录
  assert.equal(trendsOf(stats, "12", "2026-03-10").before, null);
  assert.equal(trendsOf(stats, "all", "2027-03-10").buckets.length, 25);
});

test("近 7 天按天，电耗只看行驶，太短的一天不算", () => {
  const week = trendsOf(stats, "7", "2027-03-10");
  assert.deepEqual(week.buckets.map(row => row.tick), ["3/4", "3/5", "3/6", "3/7", "3/8", "3/9", "3/10"]);
  assert.deepEqual(week.buckets.slice(4).map(row => row.per100), [null, 20, null]);
  assert.deepEqual([week.km, week.before], [54, 100]);
  assert.equal(Math.round(week.per100! * 10) / 10, 24.5);
});
