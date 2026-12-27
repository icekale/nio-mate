import assert from "node:assert/strict";
import test from "node:test";
import { chargePlan, lowVoltageLow, parkedLong, standingText, type CarStanding, type DispatchSettings } from "./dispatch";
import type { TrayCarReading } from "./tray-panel";

const HOUR = 3600_000;
const settings = (extra: Partial<DispatchSettings> = {}): DispatchSettings => ({ homeChargers: null, chargeBelow: null, longParkDays: 7, lowVoltageSoc: 60, ...extra });
const reading = (id: string, soc: number, extra: object = {}, state = 2) => ({
  id, at: 1, ok: true, error: null,
  status: { soc_status: { soc, remaining_actual_range: soc * 4, charge_state: 0, ...extra }, exterior_status: { vehicle_state: state } },
}) as unknown as TrayCarReading;
const cars = ["A", "B", "C", "D"].map(id => ({ id, name: id }));
const readings = [reading("A", 45), reading("B", 83), reading("C", 92, { charge_state: 1, estimate_charge_time: 66 }), reading("D", 30)];
const tags = (extra: Partial<DispatchSettings>, list = cars, rows = readings) => chargePlan(list, rows, settings(extra)).map(row => row.id + row.tag);

test("充电顺序跟着家里能同时充几辆走，正在充的占一个位置", () => {
  assert.deepEqual(tags({ homeChargers: 1 }), ["D接着充", "A接着充", "B不急", "C充电中"]);
  assert.deepEqual(tags({ homeChargers: 2 }), ["D先充", "A接着充", "B不急", "C充电中"]);
  assert.deepEqual(tags({ homeChargers: 3 }), ["D先充", "A先充", "B不急", "C充电中"]);
  assert.equal(chargePlan(cars, readings, settings({ homeChargers: 2 }))[3].reason, "约 1 小时 6 分钟后充满");
});

test("没有家充的不排先后，只提醒电量低的去补能；标准可以自己定", () => {
  assert.deepEqual(tags({ homeChargers: 0 }), ["D不急", "A不急", "B不急", "C充电中"]);
  assert.deepEqual(tags({ homeChargers: 0, chargeBelow: 40 }), ["D该补能", "A不急", "B不急", "C充电中"]);
  assert.deepEqual(tags({ homeChargers: 3, chargeBelow: 90 }), ["D先充", "A先充", "B接着充", "C充电中"]);
});

test("暂停的、没有车况的和在路上的车不参加排序", () => {
  const list = [{ id: "A", name: "A", paused: true }, { id: "B", name: "B" }, { id: "D", name: "D" }];
  assert.deepEqual(tags({ homeChargers: 1 }, list, [reading("A", 10), reading("D", 20, {}, 1)]), ["D行驶中", "A不排序", "B不排序"]);
});

test("停放时长和低压电瓶按自己的标准标出", () => {
  const now = 1000 * 24 * HOUR;
  const car = (hours: number, extra: Partial<CarStanding> = {}): CarStanding =>
    ({ id: "A", parkedSince: now - hours * HOUR, atLeast: false, place: null, idleSoc: 0, lowVoltage: null, ...extra });
  assert.deepEqual([0.5, 28, 200].map(hours => standingText(car(hours), now)), ["不到 1 小时", "28 小时", "8 天"]);
  assert.equal(standingText(car(28, { atLeast: true }), now), "至少 28 小时");
  assert.deepEqual([parkedLong(car(167), settings(), now), parkedLong(car(168), settings(), now), parkedLong(car(100), settings({ longParkDays: 3 }), now)], [false, true, true]);
  const battery = (front: number | null, rear: number | null) => lowVoltageLow(car(1, { lowVoltage: { front, rear, at: 1 } }), settings());
  assert.deepEqual([battery(90, 90), battery(90, 55), battery(null, 90), lowVoltageLow(car(1), settings())], [false, true, false, false]);
});
