import assert from "node:assert/strict";
import test from "node:test";
import { costReview } from "./cost";
import { kmYearBefore, spanOf, yearChange } from "./compare-year";
import type { DayStatistics, Period, VehicleStatistics } from "./statistics";

const day = (day: string, driveDistanceKm: number, usedKwh = 0): DayStatistics => ({
  day, chargeCount: 0, chargeEnergyKwh: 0, swapCount: 0, energyCost: 0, driveCount: 1, driveDistanceKm, driveMinutes: 0, driveEnergyKwh: 0, longestDriveKm: 0,
  usedKwh, usedKm: usedKwh ? driveDistanceKm : 0,
});
const bill = (day: string, cost: number | null, kind: "swap" | "charge" = "swap") => ({ day, kind, place: null, cost });
const car = (extra: Partial<VehicleStatistics>): VehicleStatistics => ({ months: [], days: [], bills: [], maintenance: [], chargesSince: "2024-01-01", ...extra });

const change = (stats: VehicleStatistics, period: Period) => yearChange(stats, period, TODAY, costReview(stats, period, TODAY).change);
const TODAY = "2026-06-15";
const both = car({
  days: [day("2024-01-01", 10), day("2025-03-01", 200, 40), day("2025-09-01", 800, 160), day("2026-03-01", 250, 45)],
  bills: [bill("2024-01-01", 50), bill("2025-02-01", 80), bill("2025-09-01", 400), bill("2026-02-01", 90), bill("2026-04-01", 30)],
});

test("一年、一个月和若干天的起止日期，不超过今天", () => {
  assert.deepEqual(spanOf("2025", TODAY), { first: "2025-01-01", last: "2025-12-31" });
  assert.deepEqual(spanOf("2026", TODAY), { first: "2026-01-01", last: TODAY });
  // 选年份时图上一格是一个月
  assert.deepEqual(spanOf("2024-02", TODAY), { first: "2024-02-01", last: "2024-02-29" });
  assert.deepEqual(spanOf({ first: "2026-06-01", last: "2026-06-30" }, TODAY), { first: "2026-06-01", last: TODAY });
  assert.equal(spanOf(null, TODAY), null);
});

test("还没过完的一年只和去年同样长的一段比，过完的和整个上一年比", () => {
  // 去年九月的 800 km 和 ¥400 不在同期里
  assert.deepEqual(change(both, "2026"), { km: "比去年同期多 25%", cost: "比去年同期多 50%", per100: "比去年同期低 10%", swaps: "比去年同期多 1 次" });
  assert.equal(change(both, "2025")!.swaps, "比上一年多 1 次");
  assert.equal(change(both, null), null);
  const march = { first: "2026-03-01", last: "2026-03-31" };
  assert.equal(change(both, march)!.km, "比去年同期多 25%");
  assert.equal(change(car({ ...both, days: both.days.map(row => row.day === "2026-03-01" ? { ...row, driveDistanceKm: 200 } : row) }), march)!.km, "和去年同期持平");
});

test("近 12 个月和前面的 12 个月比", () => {
  const year = { first: "2025-07-01", last: TODAY };
  // 前一段是 2024-07-01 到 2025-06-15
  assert.deepEqual([change(both, year)!.km, change(both, year)!.cost], ["比去年同期多 425%", "比去年同期多 550%"]);
});

test("只看几天时不比次数和花费，里程照比", () => {
  const week = change(both, { first: "2026-02-26", last: "2026-03-04" })!;
  assert.deepEqual([week.km, week.cost, week.swaps], ["比去年同期多 25%", "", ""]);
});

test("去年没有从头记录时不比", () => {
  const late = car({ ...both, days: both.days.slice(1), bills: both.bills.slice(1), chargesSince: "2025-02-01" });
  assert.deepEqual(change(late, "2026"), { km: "", cost: "", per100: "", swaps: "" });
  assert.equal(kmYearBefore(late, { first: "2026-01-01", last: TODAY }), null);
  assert.equal(kmYearBefore(both, { first: "2026-01-01", last: TODAY }), 200);
  // 还没到的月份不画去年的柱子
  assert.equal(kmYearBefore(both, spanOf("2026-09", TODAY)!), null);
});

test("有花费不知道时不比花费，其他照比", () => {
  const unknown = change(car({ ...both, bills: [...both.bills, bill("2026-05-01", null, "charge")] }), "2026")!;
  assert.deepEqual([unknown.cost, unknown.km], ["", "比去年同期多 25%"]);
});
