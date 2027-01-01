import assert from "node:assert/strict";
import test from "node:test";
import { systemWidgetBoard, trayCars, trayCarView, widgetCars, type TrayCarReading, type TrayDashboard } from "./tray-panel";

const reading = (state: number, soc: Record<string, number>, more: Record<string, unknown> = {}, ok = true) => ({
  id: "v1", at: 1, ok, error: ok ? null : "连接超时",
  status: { exterior_status: { vehicle_state: state }, soc_status: soc, door_status: { vehicle_lock_status: 1 }, ...more },
}) as unknown as TrayCarReading;
const lines = (item?: TrayCarReading) => { const { line, state, tone, note } = trayCarView(item); return [line || state, tone, note]; };

test("面板的每辆车先说要处理的事，平时只说车辆状态", () => {
  const parked = { soc: 47, charge_state: 0, remaining_range: 279, remaining_actual_range: 155 };
  const left = { door_status: { vehicle_lock_status: 0, door_ajar_rear_left_status: 0 }, window_status: { win_front_left_posn: 40 } };
  const sampled = Date.parse("2026-12-27T08:00:00Z");
  assert.deepEqual(lines(reading(2, parked)), ["已驻车", "", ""]);
  assert.deepEqual(lines(reading(2, parked, left)), ["未锁车", "warn", "左后门、左前窗没关"]);
  assert.deepEqual(lines(reading(1, parked, left)), ["行驶中", "", ""]);
  assert.deepEqual(lines(reading(3, { soc: 63, charge_state: 1, estimate_charge_time: 40, sample_time: sampled })), ["16:40 充满", "charge", ""]);
  assert.deepEqual(lines(reading(2, parked, {}, false)), ["上次读取失败", "warn", "连接超时"]);
  assert.deepEqual(lines(undefined), ["等待读取", "", ""]);
  assert.equal(trayCarView(reading(2, { soc: 14, charge_state: 0 })).low, true);
  // 暂停的车只剩旧读数，不能再说没锁车或电量低
  const paused = trayCarView(reading(2, { soc: 14, charge_state: 0 }, left), { paused: true });
  assert.deepEqual([paused.line, paused.tone, paused.note, paused.low, paused.locked], ["已暂停记录", "", "", false, null]);
  assert.equal(trayCarView(reading(2, { soc: 14, charge_state: 0 }, left), { paused: true, expired: true }).line, "已停止更新");
  assert.equal(trayCarView(reading(3, { soc: 14, charge_state: 1 })).low, false);
});

test("桌面小组件默认跟随当前车辆，固定的车不在账号里时也跟随", () => {
  const cars = trayCars({ account: { cars: [{ id: "a", name: "甲", model: "ES9" }, { id: "b", name: "乙", model: "ET7" }, { id: "c", name: "丙", model: "ET7" }] } } as TrayDashboard);
  const labels = (shown: string, current: string | null) => widgetCars(cars, shown, current).map(item => item.label);
  assert.deepEqual(labels("current", "b"), ["乙"]);
  assert.deepEqual(labels("a", "b"), ["ES9"]);
  assert.deepEqual(labels("sold", "b"), ["乙"]);
  assert.deepEqual(labels("current", null), ["ES9"]);
  assert.deepEqual(labels("all", "b"), ["ES9", "乙", "丙"]);
  assert.deepEqual(widgetCars([], "all", null), []);
});

test("系统小组件拿到的是排好的文字，没有车时说明原因", () => {
  const board = {
    account: { vehicleId: "v1", cars: [{ id: "v1", name: "甲", model: "ET7", image: "/api/car-images/k1?v=1" }, { id: "v2", name: "乙", model: "ES9", paused: true }] },
    cars: [reading(2, { soc: 71.6, charge_state: 0, remaining_range: 344, remaining_actual_range: 233.4 }), { ...reading(2, { soc: 15 }), id: "v2" }],
  } as unknown as TrayDashboard;
  const { current, note, cars } = systemWidgetBoard(board, car => `/assets/${car.model}.webp`);
  assert.deepEqual([current, note], ["v1", null]);
  assert.deepEqual(cars[0], {
    id: "v1", label: "ET7", soc: 72, range: "344 km", locked: true, low: false, line: "实际 233 km", tone: "", at: 1,
    pictures: ["/api/car-images/k1?v=1", "/assets/ET7.webp"],
  });
  // 暂停的车不再写读数是什么时候的
  assert.deepEqual([cars[1].line, cars[1].low, cars[1].at, cars[1].pictures], ["已暂停记录", false, null, ["/assets/ES9.webp"]]);
  assert.equal(systemWidgetBoard(null, () => undefined).note, "需要登录");
  assert.equal(systemWidgetBoard({ account: { vehicleId: null, cars: [] } } as unknown as TrayDashboard, () => undefined).note, "还没有车辆");
});
