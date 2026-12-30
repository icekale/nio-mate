import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { normalizeRvsVehiclePayload } from "./rvs-normalize";
import { extractVehicleStatus } from "./vehicle";

const fixture = (name: string) =>
  JSON.parse(fs.readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../fixtures/onvo", name), "utf8"));

test("乐道车况少 tyre/window/heating 块时仍能显示核心信息", () => {
  const payload = normalizeRvsVehiclePayload(fixture("status.json"));
  const status = extractVehicleStatus(payload);
  assert.ok(status);
  assert.equal(status.soc_status.soc, 62);
  assert.equal(status.soc_status.remaining_range, 520);
  assert.equal(status.exterior_status.mileage, 1234.5);
  assert.equal(status.vehicle_id, "onvo-veh-1");
  assert.equal(status.window_status.win_front_left_posn, undefined);
  assert.equal(status.heating_status.steer_wheel_heat_sts, 0);
});

test("乐道平铺的 RVS 字段能归一化到 data.status", () => {
  const payload = normalizeRvsVehiclePayload({
    result_code: "success",
    data: {
      vehicle_id: "onvo-veh-1",
      soc: { soc: 50, remaining_range: 400 },
      exterior: { vehicle_state: 2, mileage: 10 },
      position: { latitude: 31.23, longitude: 121.47 },
      hvac: { temperature: 20, outside_temperature: 10 },
      door: { vehicle_lock_status: 1 },
      connection: { connected: true },
      special: {},
      offcar_mode_status: { pet_mode: 0 },
    },
  });
  const status = extractVehicleStatus(payload);
  assert.ok(status);
  assert.equal(status.soc_status.soc, 50);
  assert.equal(status.door_status.vehicle_lock_status, 1);
  assert.equal(status.position_status.latitude, 31.23);
});

test("萤火虫真实抓包的平铺车况能读全部段，含车型模式和灯光", () => {
  const raw = JSON.parse(
    fs.readFileSync(
      path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../fixtures/firefly/status.json"),
      "utf8",
    ),
  );
  const status = extractVehicleStatus(normalizeRvsVehiclePayload(raw));
  assert.ok(status);
  assert.equal(status.soc_status.soc, 66);
  assert.equal(status.tyre_status?.front_left_wheel_press_bar, 2.5);
  assert.equal(status.tyre_status?.front_left_wheel_temp, 10);
  assert.equal(status.window_status.win_rear_right_posn, 0);
  assert.equal(status.heating_status.seat_heat_frnt_le_sts, 0);
  assert.equal(status.light_status?.head_light_on, 0);
  assert.equal(status.mode_status?.id, "00000000000000000000000000000001");
  assert.equal(status.fota_status.current_version, "FY25.G1.1.DE_xdryhg*2.1.5");
  assert.equal(status.maintain_status.maintain_status, 0);
  assert.equal(status.offcar_mode_status.camping_mode, 0);
});
