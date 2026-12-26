import assert from "node:assert/strict";
import test from "node:test";
import type { VehicleResponse } from "./vehicle";
import { openings, vehicleIssues } from "./vehicle-issues";

const car = (state: number, blocks: Record<string, Record<string, number>>) =>
  ({ data: { status: { exterior_status: { vehicle_state: state }, ...blocks } } }) as unknown as VehicleResponse;
const careless = {
  soc_status: { soc: 16, charge_state: 0 },
  door_status: { vehicle_lock_status: 0, door_ajar_front_left_status: 1, door_ajar_rear_left_status: 0 },
  window_status: { win_front_left_posn: 40, win_front_right_posn: 0, sun_roof_posn: 101 },
};

test("驻车后说明未锁车、没关的门窗和电量偏低，行驶中不提示", () => {
  assert.deepEqual(vehicleIssues(car(2, careless)), ["未锁车", "左后门、左前窗没关", "电量偏低"]);
  assert.deepEqual(vehicleIssues(car(1, careless)), []);
});

test("车辆没有上报的门窗不当作已关好", () => {
  assert.deepEqual(openings(car(2, { door_status: { door_ajar_front_left_status: 1 } })), { doors: [], windows: null });
});
