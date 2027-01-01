import assert from "node:assert/strict";
import test from "node:test";
import { buildTimeline, type DriveRecord, type EnergySessionRecord, type VehicleStateRecord } from "./timeline";
import { dayCurve, dayPlaces, dayRows, itemsByDay, itemsWithin, placeOf, totalsOf, unlistedWithin } from "./timeline-days";

const at = (day: number, hour: number, minute = 0) => new Date(2026, 11, day, hour, minute).getTime();
const drive = (id: string, startAt: number, endAt: number, startSoc: number, endSoc: number) =>
  ({ id, startAt, endAt, startSoc, endSoc, distanceKm: 20, durationMin: (endAt - startAt) / 60_000, energyKwh: 3 }) as DriveRecord;
const stay = (id: string, startAt: number, endAt: number | null, startSoc: number, endSoc: number | null) =>
  ({ id, state: "parked", startAt, endAt, startSoc, endSoc, place: "家", moved: false }) as VehicleStateRecord;

const items = buildTimeline(
  [drive("a", at(20, 8), at(20, 9), 80, 76), drive("b", at(24, 23), at(25, 1), 72, 60)], [],
  [stay("p", at(20, 9), at(24, 23), 76, 72), stay("q", at(25, 1), at(27, 7), 60, 59)],
);

test("时间线按天排，一直停着的几天合成一行，跨零点的行程两天都画", () => {
  const rows = dayRows(items, { first: "2026-12-20", last: "2026-12-27" }, at(27, 10));
  assert.deepEqual(rows.map(row => [row.first, row.last, !!row.stay]), [
    ["2026-12-26", "2026-12-27", true], ["2026-12-25", "2026-12-25", false], ["2026-12-24", "2026-12-24", false],
    ["2026-12-21", "2026-12-23", true], ["2026-12-20", "2026-12-20", false],
  ]);
  const [, next, night] = rows;
  assert.deepEqual([night, next].map(row => { const { left, width } = placeOf(row.stretches.find(({ item }) => item.kind === "drive")!, row); return [left, width].map(value => Math.round(value * 24) / 100); }), [[23, 1], [0, 1]]);
  // 零点的电量按比例取
  assert.deepEqual([dayCurve(night).at(-1)?.soc, dayCurve(next)[0].soc], [66, 66]);
});

test("停着时电量变多，零点的电量不估算；停车和行程的读数不同时以行程为准", () => {
  const charged = buildTimeline([drive("a", at(20, 8), at(20, 9), 80, 30), drive("b", at(21, 8), at(21, 9), 90, 86)], [], [stay("p", at(20, 9), at(21, 8), 30, 88)]);
  const [next, first] = dayRows(charged, { first: "2026-12-20", last: "2026-12-21" }, at(21, 9));
  assert.deepEqual([first, next].map(row => dayCurve(row).map(point => point.soc)), [[80, 30], [90, 86]]);
});

test("开到换电站前就下了单，曲线上的新电池读数从换好开走时开始", () => {
  const drives = [drive("a", at(20, 8), at(20, 9, 2), 28, 12), drive("b", at(20, 9, 7), at(20, 10), 90, 80)];
  const swap = { id: "s", kind: "swap", source: "swap_order", energySource: "trips", startAt: at(20, 9), endAt: null,
    startSoc: 12, endSoc: 90, energyKwh: 58.6 } as EnergySessionRecord;
  const [row] = dayRows(buildTimeline(drives, [swap], []), { first: "2026-12-20", last: "2026-12-20" }, at(20, 11));
  assert.deepEqual(dayCurve(row).map(point => point.soc), [28, 12, 12, 90, 80]);
  assert.equal(row.stretches.find(({ item }) => item.kind === "swap")?.item.endSoc, 90);
  const finished = { ...swap, endAt: at(20, 9, 6) };
  const [known] = dayRows(buildTimeline([], [finished], []), { first: row.first, last: row.last });
  assert.deepEqual(dayCurve(known).map(point => [point.at, point.soc]), [[swap.startAt, 12], [finished.endAt, 90]]);
});

test("一天去过的地方连成一句，中间的地点不重复", () => {
  const go = (hour: number, startPlace: string, endPlace: string) => ({ ...drive(`${hour}`, at(20, hour), at(20, hour, 30), 80, 79), startPlace, endPlace });
  const places = (drives: DriveRecord[]) => dayPlaces(buildTimeline(drives, [], []).reverse());
  assert.deepEqual(places([go(8, "家", "公司"), go(18, "公司", "上海市示例区示例路")]), ["家", "公司", "示例路"]);
  assert.deepEqual(places([go(8, "上海市示例区示例路", "江苏省苏州市演示区演示路"), go(18, "江苏省苏州市演示区演示路", "上海市示例区示例路")]), ["上海 · 示例路", "苏州 · 演示路", "上海 · 示例路"]);
  assert.deepEqual(places([go(8, "家", "甲"), go(9, "甲", "乙"), go(10, "乙", "丙"), go(11, "丙", "丁"), go(12, "丁", "戊"), go(13, "戊", "家")]), ["家", "甲", "乙", "途中 3 处", "家"]);
});

test("里程只算在出发的那天", () => {
  const days = itemsByDay(items);
  assert.deepEqual(["2026-12-24", "2026-12-25"].map(day => totalsOf(itemsWithin(days, { first: day, last: day })).km), [20, 0]);
});

test("只有每天里程的日子算进里程，不算进次数和时间", () => {
  const unlistedKm = new Map([["2026-12-18", 86.5], ["2026-12-19", 13.5]]);
  const totals = (first: string, last: string) => {
    const { km, unlistedKm: unlisted, drives, driveMinutes } = totalsOf(itemsWithin(itemsByDay(items), { first, last }), unlistedWithin(unlistedKm, { first, last }));
    return [km, unlisted, drives, driveMinutes];
  };
  assert.deepEqual(totals("2026-12-18", "2026-12-24"), [140, 100, 2, 180]);
  assert.deepEqual(totals("2026-12-19", "2026-12-19"), [13.5, 13.5, 0, 0]);
  assert.deepEqual(totals("2026-12-20", "2026-12-24"), [40, 0, 2, 180]);
});
