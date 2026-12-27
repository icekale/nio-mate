import assert from "node:assert/strict";
import test from "node:test";
import { trayCarView, type TrayCarReading } from "./tray-panel";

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
  assert.equal(trayCarView(reading(3, { soc: 14, charge_state: 1 })).low, false);
});
