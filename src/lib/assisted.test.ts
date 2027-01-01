import assert from "node:assert/strict";
import test from "node:test";
import { assistedSteps, assistedSummary, type AssistedDriving, type AssistedUse } from "./assisted";
import type { VehicleStatistics } from "./statistics";

const use = (extra: Partial<AssistedUse>): AssistedUse => ({ km: 0, highwayKm: 0, cityKm: 0, unsplitKm: 0, drivenKm: 0, zeroTouch: 0, zeroBrake: 0, parkings: 0, oneGo: 0, ...extra });
const assistedDriving: AssistedDriving = {
  total: use({ km: 110, highwayKm: 60, cityKm: 20, unsplitKm: 25, drivenKm: 400, parkings: 9, oneGo: 4, zeroTouch: 3 }),
  days: { "2025-12-31": [30, 1800], "2026-10-05": [50, 3600], "2026-10-06": [30, 1800] },
  months: { "2025-12": use({ km: 30, unsplitKm: 25, drivenKm: 100 }), "2026-10": use({ km: 80, highwayKm: 60, cityKm: 20, drivenKm: 160, parkings: 9, oneGo: 4 }) },
  streak: 1, bestStreak: 5,
  milestones: [
    { kind: "nop_distance", progress: 6178, levels: [{ value: 5000, reached: "2026-10-15", percent: 30 }, { value: 30000, reached: null, percent: 2 }, { value: 2000, reached: "2026-09-25", percent: 49 }] },
    { kind: "sapa_count", progress: null, levels: [{ value: 5000, reached: "2026-10-16", percent: 0 }] },
    { kind: "something_new", progress: 1, levels: [{ value: 2, reached: null, percent: null }] },
  ],
};
const day = (name: string, km: number) => ({ day: name, driveDistanceKm: km }) as VehicleStatistics["days"][number];
const car = { months: [], days: [day("2026-10-05", 100), day("2026-10-06", 60), day("2026-10-09", 40)], bills: [], maintenance: [], assistedDriving } as VehicleStatistics;
const without = { ...car, assistedDriving: null };

test("assisted driving follows the chosen time, and cars NIO says nothing about do not lower the share", () => {
  const year = assistedSummary([car, without], "2026", ["2026-09", "2026-10"])!;
  assert.deepEqual([year.km, year.share, year.hours, year.days, year.counts?.parkings], [80, 0.5, 1.5, 2, 9]);
  assert.deepEqual(year.rows.map(row => [row.highwayKm, row.cityKm]), [[0, 0], [60, 20]]);

  const all = assistedSummary([car, car], null, ["2025", "2026"])!;
  assert.deepEqual([all.km, all.share, all.days], [220, 0.275, 3]);

  // NIO counts parking by the month, so a few days have only the distance.
  const week = assistedSummary([car], { first: "2026-10-05", last: "2026-10-11" }, ["2026-10-05", "2026-10-07"].map(day => ({ first: day, last: day })))!;
  assert.deepEqual([week.km, week.share, week.counts, week.rows.map(row => row.km)], [80, 0.4, null, [50, 0]]);
  // 自选日期较长时一格是一个月，首尾只算选中的那几天
  const months = assistedSummary([car], { first: "2025-12-01", last: "2026-10-05" }, [{ first: "2025-12-01", last: "2025-12-31" }, { first: "2026-10-01", last: "2026-10-05" }])!;
  assert.deepEqual([months.rows.map(row => row.km), months.counts, months.split], [[30, 50], null, false]);
  // 整月时照按月统计的算，正在过的这个月到今天为止也算
  const whole = assistedSummary([car], { first: "2025-12-01", last: "2026-10-05" }, [{ first: "2025-12-01", last: "2025-12-31" }, { first: "2026-10-01", last: "2026-10-05" }], "2026-10-05")!;
  assert.deepEqual([whole.rows.map(row => [row.km, row.highwayKm]), whole.counts?.parkings, whole.split], [[[30, 0], [80, 60]], 9, true]);
  // 看一个月时有次数，每天的柱子只有里程
  const october = assistedSummary([car], { first: "2026-10-01", last: "2026-10-31" }, [{ first: "2026-10-05", last: "2026-10-05" }])!;
  assert.deepEqual([october.counts?.parkings, october.split, october.rows[0].km], [9, false, 50]);
  assert.equal(assistedSummary([without], null, []), null);
});

test("each milestone shows the way to the next level and the last one reached", () => {
  assert.deepEqual(assistedSteps(assistedDriving), [
    { name: "NOP+ 里程", unit: "km", progress: 6178, next: 30000, last: { value: 5000, day: "2026-10-15", percent: 30 } },
    { name: "智能泊车", unit: "次", progress: null, next: null, last: { value: 5000, day: "2026-10-16", percent: 0 } },
  ]);
});
