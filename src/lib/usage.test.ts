import assert from "node:assert/strict";
import test from "node:test";
import type { DayStatistics, MonthStatistics } from "./statistics";
import { comparedToDate, heatCuts, heatLevel, monthWeeks, periodReview, shanghaiToday, shiftMonth, weekOf, weeksBetween } from "./usage";

const month = (name: string, extra: Partial<MonthStatistics>): MonthStatistics => ({
  month: name, chargeCount: 0, chargeEnergyKwh: 0, chargeCost: 0, swapCount: 0, swapCost: 0, parkingCost: 0,
  driveCount: 0, driveDistanceKm: 0, driveMinutes: 0, driveEnergyKwh: 0, longestDriveKm: 0,
  odometerStartKm: null, odometerEndKm: null, ...extra,
});
const day = (name: string, driveDistanceKm: number): DayStatistics =>
  ({
  day: name, chargeCount: 0, chargeEnergyKwh: 0, swapCount: 0, energyCost: 0, driveCount: 1, driveDistanceKm, driveMinutes: 0, driveEnergyKwh: 0,
  longestDriveKm: driveDistanceKm,
});
const stats = {
  months: [
    month("2026-01", { swapCount: 1, swapCost: 90 }),
    month("2026-02", { swapCount: 3, swapCost: 240, driveCount: 2, driveDistanceKm: 70, longestDriveKm: 50 }),
  ],
  days: [day("2026-02-03", 50), day("2026-02-09", 20)],
  bills: ["甲站", "乙站", "甲站"].map(place => ({ day: "2026-02-03", kind: "swap" as const, place, cost: 80 })),
  maintenance: [],
};

test("a review states only what the data shows and compares finished periods", () => {
  assert.deepEqual(periodReview(stats, "2026-02", "2026-03-05"), [
    "行驶 70 km，共 2 次；最长一次 50 km。",
    "开得最多的一天是 2 月 3 日，50 km。",
    "换电 3 次，花费 ¥240；去得最多的是甲站，2 次。",
    "比上个月换电多 2 次，补能花费多 ¥150。",
  ]);
  assert.equal(periodReview(stats, "2026-02", "2026-02-20").length, 3, "the running month is not compared");
  assert.deepEqual(periodReview(stats, "2026-01", "2026-03-05"), ["换电 1 次，花费 ¥90。"], "no earlier month to compare with");
  assert.deepEqual(periodReview(stats, "2025-12"), []);
  assert.equal(periodReview(stats, "2026", "2027-01-01")[0], "行驶 70 km，共 2 次；最长一次 50 km。");
});

test("没过完的月份与上个月同样长的一段相比，没有从头记录的不比较", () => {
  const bill = (name: string, kind: "swap" | "charge", cost: number | null) => ({ day: name, kind, place: null, cost });
  const running = {
    months: [], maintenance: [],
    days: [day("2026-01-01", 30), day("2026-01-20", 500), day("2026-02-05", 80)],
    bills: [bill("2025-12-01", "swap", 80), bill("2026-01-05", "swap", 80), bill("2026-01-25", "swap", 80), bill("2026-02-02", "swap", 100), bill("2026-02-08", "swap", 100)],
  };
  assert.equal(comparedToDate(running, "2026-02", "2026-02-10"), "比上个月同期行驶多 50 km，换电多 1 次，补能花费多 ¥120。");
  // 充电从二月才开始记录，不能说比一月多，花费也没有可比性
  const charged = { ...running, bills: [...running.bills, bill("2026-02-09", "charge", 12)] };
  assert.equal(comparedToDate(charged, "2026-02", "2026-02-10"), "比上个月同期行驶多 50 km，换电多 1 次。");
  assert.equal(comparedToDate({ ...running, days: running.days.slice(1), bills: [] }, "2026-02", "2026-02-10"), null);
  // 二月没有 31 日，比到二月底
  assert.equal(comparedToDate({ ...running, days: [day("2026-02-01", 10), day("2026-02-28", 10), day("2026-03-30", 5)], bills: [] }, "2026-03", "2026-03-31"),
    "比上个月同期行驶少 15 km。");
});

test("一周的回顾跨月也算在一起，与上周比较", () => {
  const week = weekOf("2026-03-01");
  assert.deepEqual(week, { first: "2026-02-23", last: "2026-03-01" });
  const running = { months: [], maintenance: [], bills: [], days: [day("2026-02-16", 10), day("2026-02-22", 40), day("2026-02-23", 30), day("2026-03-01", 50)] };
  assert.deepEqual(periodReview(running, week, "2026-03-10"), [
    "行驶 80 km，共 2 次；最长一次 50 km。", "开得最多的一天是 3 月 1 日，50 km。", "比上周行驶多 30 km。",
  ]);
  // 周二只与上周一、周二相比
  assert.equal(periodReview(running, week, "2026-02-24").pop(), "比上周同期行驶多 20 km。");
});

test("calendar weeks start on Monday and cover leap years", () => {
  const february = monthWeeks("2028-02");
  assert.deepEqual(february[0], [null, "2028-02-01", "2028-02-02", "2028-02-03", "2028-02-04", "2028-02-05", "2028-02-06"]);
  assert.equal(february.flat().filter(Boolean).at(-1), "2028-02-29");
  assert.equal(weeksBetween("2028-01-01", "2028-12-31").flat().filter(Boolean).length, 366);
  assert.equal(shiftMonth("2026-01", -1), "2025-12");
  assert.equal(shanghaiToday(Date.UTC(2026, 0, 31, 17)), "2026-02-01");
});

test("日历颜色按天数分档，一次长途不会让其他日子都成最浅的颜色", () => {
  const km = [...Array.from({ length: 99 }, (_, i) => i + 1), 1_200], cuts = heatCuts([0, ...km]);
  const days = [1, 2, 3, 4].map(level => km.filter(value => heatLevel(value, cuts) === level).length);
  assert.deepEqual(days, [31, 40, 25, 4]);
  assert.deepEqual([heatLevel(0, cuts), heatLevel(0.1, cuts)], [0, 1]);
  // 每天都一样多，或只有一天时，不会报错
  assert.equal(heatLevel(5, heatCuts([5, 5, 5])), 1);
  assert.deepEqual(heatCuts([]), [0, 0, 0]);
});

test("最早的几个月只有每天的里程，不写成 0 次；充电没有从头记录时不比较花费", () => {
  const old = {
    recordedSince: "2026-02-20", bills: [], maintenance: [],
    months: [
      month("2026-01", { driveDistanceKm: 90, driveUnlistedKm: 90, swapCount: 1, swapCost: 80 }),
      month("2026-02", { driveDistanceKm: 70, driveUnlistedKm: 50, driveCount: 1, longestDriveKm: 20, swapCount: 1, swapCost: 80, chargeCount: 1, chargeCost: 9 }),
    ],
    days: [{ ...day("2026-01-05", 90), driveCount: 0 }, { ...day("2026-02-03", 50), driveCount: 0 }, day("2026-02-21", 20)],
  };
  assert.equal(periodReview(old, "2026-01", "2026-03-05")[0], "行驶 90 km。");
  const february = periodReview(old, "2026-02", "2026-03-05");
  assert.deepEqual([february[0], february.at(-1)], ["行驶 70 km，有单次记录的 1 次；最长一次 20 km。", "比上个月行驶少 20 km。"]);
});

test("推算的充电只写度数，不写也不比较次数；不知道花费时不当成没花钱，也不拿来比较", () => {
  const charging = {
    ...stats, recordedSince: "2026-02-20", chargesSince: "2025-06-01", bills: [{ day: "2026-02-25", kind: "charge" as const, place: null, cost: 12 }],
    days: [{ ...day("2026-01-01", 40), chargeCount: 1, chargeEstimatedCount: 1 }, { ...day("2026-02-10", 40), chargeCount: 2, chargeEstimatedCount: 2 }, day("2026-02-25", 40)],
    months: [
      month("2026-01", { chargeCount: 1, chargeEstimatedCount: 1, chargeEnergyKwh: 30, driveCount: 1, driveDistanceKm: 40 }),
      month("2026-02", { chargeCount: 3, chargeEstimatedCount: 2, chargeEnergyKwh: 80, chargeCost: 12, driveCount: 2, driveDistanceKm: 80 }),
    ],
  };
  const february = periodReview(charging, "2026-02", "2026-03-05");
  assert.ok(february.includes("充电约 80 kWh（含按行程推算的），花费 ¥12 起。"), february.join());
  assert.ok(february.includes("比上个月行驶多 40 km。"), february.join());
  assert.ok(periodReview(charging, "2026-01", "2026-03-05").includes("充电约 30 kWh（含按行程推算的），没有花费记录。"));
  assert.equal(comparedToDate(charging, "2026-02", "2026-02-28"), "比上个月同期行驶多 40 km。");

  // 都在有电价的地方充的
  const home = (name: string, cost: number) => ({ day: name, kind: "charge" as const, place: "家", cost, estimated: true });
  const priced = {
    ...charging, bills: [home("2026-01-01", 15), home("2026-02-10", 10), home("2026-02-10", 10), ...charging.bills],
    months: [{ ...charging.months[0], chargeCost: 15 }, { ...charging.months[1], chargeCost: 32 }],
  };
  const review = periodReview(priced, "2026-02", "2026-03-05");
  assert.ok(review.includes("充电约 80 kWh（含按行程推算的），花费 ¥32。"), review.join());
  assert.ok(review.includes("比上个月行驶多 40 km，补能花费多 ¥17。"), review.join());
  assert.equal(comparedToDate(priced, "2026-02", "2026-02-28"), "比上个月同期行驶多 40 km，补能花费多 ¥17。");
});
