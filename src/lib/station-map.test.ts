import assert from "node:assert/strict";
import test from "node:test";
import { askStation, batteryKwh, kmText, minutesText, movedAway, packOf, planConsumption, searchKm, shownStations, stationKey, swapBeside, takeStation, usualConsumption, visitCounts, type MapStation } from "./station-map";
import type { DriveRecord } from "./timeline";

test("看得见多大就查多大，其他品牌只查附近", () => {
  assert.equal(searchKm(3.14, false), 3.1);
  assert.equal(searchKm(0.2, false), 1);
  assert.equal(searchKm(900, false), 30);
  assert.equal(searchKm(12, true), 5);
});

test("地图移开或拉远以后才提示重新查找", () => {
  const searched = { lat: 30, lng: 120, km: 8 };
  assert.equal(movedAway(searched, { lat: 30.01, lng: 120 }, 6, false), false);
  assert.equal(movedAway(searched, { lat: 30.05, lng: 120 }, 6, false), true);
  assert.equal(movedAway(searched, { lat: 30, lng: 120 }, 20, false), true);
  // 其他品牌最多只能查 5 公里，拉远了再查也一样
  assert.equal(movedAway({ ...searched, km: 5 }, { lat: 30, lng: 120 }, 20, true), false);
});

test("同一座站的几种写法算在一起", () => {
  assert.equal(stationKey("【限高】北京方向G1示例高速东山服务区 蔚来换电站"), stationKey("蔚来换电站 G1示例高速东山服务区北京方向"));
  assert.notEqual(stationKey("北京方向G1示例高速东山服务区"), stationKey("上海方向G1示例高速东山服务区"));
  const visits = visitCounts([{ name: "示例路 蔚来换电站", count: 3 }, { name: "【2号站】示例路", count: 2 }]);
  assert.equal(visits.get(stationKey("示例路 蔚来换电站")), 5);
});

test("按种类和能不能用筛选", () => {
  const station = (kind: MapStation["kind"], closed: string | null) => ({ kind, closed }) as MapStation;
  const all = [station("swap", null), station("swap", "维护中"), station("other", null)];
  assert.equal(shownStations(all, new Set(["swap"]), false).length, 2);
  assert.deepEqual(shownStations(all, new Set(["swap", "other"]), true), [all[0], all[2]]);
});

test("充电站旁边的换电站，服务区只算同一个方向的", () => {
  const station = (name: string, kind: MapStation["kind"], lat = 30) => ({ name, kind, lat, lng: 120 }) as MapStation;
  const charge = station("示例市创意园 蔚来超充站", "nio"), beside = station("示例市创意园 蔚来换电站", "swap", 30.001), far = station("示例市体育中心 蔚来换电站", "swap", 30.004);
  assert.equal(swapBeside(charge, [far, station("示例市北门 蔚来换电站", "swap", 30.002), beside, charge]), beside);
  assert.equal(swapBeside(charge, [charge, far, station("别的 充电站", "other")]), null);
  assert.equal(swapBeside(beside, [beside, charge, station("另一座 蔚来换电站", "swap")]), null);
  const across = station("【涵洞互通】上海方向G1示例高速东山服务区 蔚来换电站", "swap"), same = station("北京方向G1示例高速东山服务区 蔚来换电站", "swap", 30.002);
  assert.equal(swapBeside(station("北京方向 G1示例高速东山服务区 蔚来超充站", "nio"), [across, same]), same);
  assert.equal(swapBeside(station("G1示例高速东山服务区北京方向 蔚来超充站", "nio"), [across]), null);
  assert.equal(swapBeside(station("G1示例高速东山服务区 蔚来超充站", "nio"), [across]), across);
});

test("长途够多时只按长途的电耗，合并行程不算", () => {
  const drive = (km: number, per100: number, tripId?: string) => ({ distanceKm: km, startSoc: 90, endSoc: 50, energyKwh: km * per100 / 100, tripId }) as DriveRecord;
  assert.equal(usualConsumption([]), null);
  assert.equal(usualConsumption([drive(10, 12), drive(30, 16)]), 15);
  assert.equal(usualConsumption([drive(10, 12), drive(100, 20), drive(100, 20), drive(200, 22), drive(300, 40, "trip")]), 21);
});

test("电池度数先用蔚来读到的，再用填写的，换过的按日期", () => {
  const settings = { usableKwh: 70, capacityChanges: [{ from: "2026-06-01", usableKwh: 95 }, { from: "2027-06-01", usableKwh: 145 }] };
  assert.equal(batteryKwh({ settings, measuredKwh: 91.26 }, "2026-12-31"), 91.3);
  assert.equal(batteryKwh({ settings }, "2026-12-31"), 95);
  assert.equal(batteryKwh({ settings }, "2026-01-01"), 70);
  assert.equal(batteryKwh({}, "2026-12-31"), null);
});

test("规划用标称度数，电耗按实际能用的度数折算", () => {
  assert.deepEqual([73.4, 66, 91, 97, 100.3, 57, 139].map(packOf), [75, 70, 100, 100, 100, 60, 150]);
  assert.deepEqual([packOf(null), packOf(300)], [null, null]);
  assert.equal(planConsumption(15.3, 75, 73.4), 15.6);
  assert.equal(planConsumption(18, 100, 90), 20);
  // 自己选了另一种电池，或不知道实际度数时不折算
  assert.equal(planConsumption(18, 100, 73.4), 18);
  assert.equal(planConsumption(18, 100, null), 18);
});

test("距离和时间的写法", () => {
  assert.deepEqual([kmText(0.199), kmText(1.848), kmText(1221.9)], ["199 米", "1.8 km", "1222 km"]);
  assert.deepEqual([minutesText(847), minutesText(120), minutesText(21), minutesText(0)], ["14 小时 7 分钟", "2 小时", "21 分钟", "0 分钟"]);
});

test("从另一页点过来的站只用一次，存的内容坏了也照样能打开", () => {
  const kept = new Map<string, string>();
  Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value), removeItem: (key: string) => kept.delete(key) } });
  assert.equal(takeStation(), null);
  askStation({ name: "示例站", at: { lat: 30, lng: 120 } });
  assert.deepEqual(takeStation(), { name: "示例站", at: { lat: 30, lng: 120 } });
  assert.equal(takeStation(), null);
  kept.set("nio-station", "{");
  assert.equal(takeStation(), null);
});
