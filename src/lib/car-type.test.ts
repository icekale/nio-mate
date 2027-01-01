import assert from "node:assert/strict";
import test from "node:test";
import { carType } from "./car-type";
import type { MonthStatistics, VehicleStatistics } from "./statistics";
import type { DriveRecord } from "./timeline";

/** 第 `day` 天北京时间 `hour` 点出发；`place` 不同就是不同的地方 */
const drive = (day: number, hour: number, km: number, place: number | null): DriveRecord => ({
  id: `${day}-${hour}`, startAt: Date.UTC(2026, 2, day, hour - 8), endAt: Date.UTC(2026, 2, day, hour - 7), durationMin: 60, distanceKm: km, startLat: null, startLng: null,
  endLat: place === null ? null : 31 + place * 0.02, endLng: place === null ? null : 121, startSoc: null, endSoc: null, startRangeKm: null, endRangeKm: null, startMileage: null, endMileage: null,
  avgSpeedKmh: null, maxSpeedKmh: null, energyKwh: null, outsideTempAvg: null, insideTempAvg: null,
});
const statistics = (harsh: number, habitKm = 1000) =>
  ({ months: [{ month: "2026-03", accelerations: harsh, brakings: 0, turns: 0, habitKm } as MonthStatistics], days: [], bills: [], maintenance: [] }) as VehicleStatistics;
const days = Array.from({ length: 31 }, (_, i) => i + 1);

test("每天准点上下班、开得稳的是 ISTJ；随时出门、去远处新地方、急加速多的是 ENFP", () => {
  const commute = days.flatMap(day => [drive(day, 7, 9, 0), drive(day, 18, 9, 1)]);
  const steady = carType(commute, statistics(2), "2026").type!;
  assert.deepEqual([steady.code, steady.name, steady.hours], ["ISTJ", "通勤标兵", "早起"]);
  assert.deepEqual(steady.axes.map(row => [row.letter, row.other, row.strength > 0.8]), [["I", "E", true], ["S", "N", true], ["T", "F", true], ["J", "P", true]]);
  assert.deepEqual(steady.axes.map(row => row.fact),
    ["单程 30 km 以上的占里程的 0%", "100% 的行程去的是最常去的 5 个地方", "每百公里急加速、急减速和急转弯共 0.2 次", "100% 的日子在同一个小时里出门"]);

  const roaming = days.map(day => drive(day, 9 + day % 13, 80, day));
  const wild = carType(roaming, statistics(40), "2026").type!;
  assert.equal(wild.code, "ENFP");
  assert.equal(wild.hours, null);
});

test("凌晨出门算前一天的晚归，不算第二天的早出", () => {
  const late = days.flatMap(day => [drive(day, 22, 9, 0), drive(day, 25, 9, 1)]);
  const type = carType(late, statistics(2), "2026").type!;
  assert.deepEqual([type.axes[3].letter, type.axes[3].fact, type.hours], ["J", "100% 的日子在同一个小时里出门", "夜行"]);
});

test("记录不够时写明缺什么，不硬凑四个字母", () => {
  const commute = days.map(day => drive(day, 7, 9, 0));
  assert.deepEqual(carType(commute.slice(0, 29), statistics(2), "2026"), { type: null, missing: "有 30 次行程后才算得出来，现在有 29 次。" });
  assert.equal(carType(commute, statistics(2), "2025").missing, "有 30 次行程后才算得出来，现在有 0 次。");
  assert.match(carType(days.map(day => drive(day, 7, 9, null)), statistics(2), "2026").missing!, /地点/);
  assert.match(carType(commute, statistics(2, 50), "2026").missing!, /急加速/);
  assert.equal(carType(commute, statistics(2), "").type?.code, "ISTJ");
});
