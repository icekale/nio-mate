import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import {
  collectVehicleAlerts,
  DEFAULT_VEHICLE_ALERT_CONFIG,
  dispatchVehicleAlerts,
  readVehicleAlertConfig,
  setVehicleAlertHandler,
  type VehicleAlert,
  type VehicleAlertConfig,
} from "./vehicle-alerts.js";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "nio-alerts-"));
let dataDir = "";

beforeEach(() => {
  dataDir = fs.mkdtempSync(path.join(root, "case-"));
  process.env.NIO_DATA_DIR = dataDir;
  delete process.env.NIO_NOTIFY_WEBHOOK;
  delete process.env.NIO_ALERT_LOW_SOC;
  delete process.env.NIO_ALERT_COOLDOWN_MIN;
  setVehicleAlertHandler(null);
});

after(() => {
  setVehicleAlertHandler(null);
  delete process.env.NIO_DATA_DIR;
  fs.rmSync(root, { recursive: true, force: true });
});

function payload(status: Record<string, unknown>) {
  return { data: { status } };
}

function alertKeys(status: Record<string, unknown>, config: VehicleAlertConfig = DEFAULT_VEHICLE_ALERT_CONFIG) {
  return collectVehicleAlerts(status, config).map((alert) => alert.key).sort();
}

const closedDoors = {
  door_ajar_front_left_status: 1,
  door_ajar_front_right_status: 1,
  door_ajar_rear_left_status: 1,
  door_ajar_rear_right_status: 1,
  engine_hood_ajar_status: 1,
  tailgate_ajar_status: 1,
  second_charge_port_ajar_status: 1,
};

test("low battery alerts when not charging and respects the threshold", () => {
  assert.deepEqual(alertKeys({ soc_status: { soc: 20, charge_state: 0 } }), ["low_battery"]);
  assert.deepEqual(alertKeys({ soc_status: { soc: 21, charge_state: 0 } }), []);
  assert.deepEqual(alertKeys({ soc_status: { soc: 12, charge_state: 1 } }), []);
  assert.deepEqual(alertKeys({ soc_status: { soc: 12, charge_state: 3 } }), ["low_battery"]);
  const [alert] = collectVehicleAlerts({
    soc_status: { soc: 15, charge_state: 0, remaining_actual_range: 68 },
  }, DEFAULT_VEHICLE_ALERT_CONFIG);
  assert.match(alert.body, /15%/);
  assert.match(alert.body, /68 km/);
});

test("unlocked alert only applies to parked or charging vehicles with all doors closed", () => {
  const base = {
    exterior_status: { vehicle_state: 2 },
    door_status: { vehicle_lock_status: 0, ...closedDoors },
  };
  assert.deepEqual(alertKeys(base), ["unlocked"]);
  assert.deepEqual(alertKeys({ ...base, exterior_status: { vehicle_state: 3 } }), ["unlocked"]);
  assert.deepEqual(alertKeys({ ...base, exterior_status: { vehicle_state: 1 } }), []);
  assert.deepEqual(alertKeys({ ...base, door_status: { vehicle_lock_status: 1, ...closedDoors } }), []);
  assert.deepEqual(alertKeys({
    ...base,
    door_status: { vehicle_lock_status: 0, ...closedDoors, door_ajar_front_left_status: 0 },
  }), []);
  assert.deepEqual(alertKeys({
    ...base,
    door_status: { vehicle_lock_status: 0, ...closedDoors, tailgate_ajar_status: 0 },
  }), []);
});

test("charge complete fires once per rising edge", () => {
  const charging = payload({ soc_status: { soc: 90, charge_state: 1 } });
  const complete = payload({ soc_status: { soc: 95, charge_state: 2 } });
  assert.deepEqual(alertKeys({ soc_status: { soc: 95, charge_state: 2 } }), ["charge_complete"]);

  assert.deepEqual(dispatchVehicleAlerts(complete, { now: 1_000, dataDir }).map((a) => a.key), ["charge_complete"]);
  assert.deepEqual(dispatchVehicleAlerts(complete, { now: 2_000, dataDir }), []);
  assert.deepEqual(dispatchVehicleAlerts(charging, { now: 3_000, dataDir }), []);
  assert.deepEqual(dispatchVehicleAlerts(complete, { now: 4_000, dataDir }).map((a) => a.key), ["charge_complete"]);
});

test("tyre alert catches low/high pressure and high temperature", () => {
  const tyre = (press: number, temp = 30) => ({
    front_left_wheel_press_bar: press,
    front_left_wheel_temp: temp,
    front_right_wheel_press_bar: 2.5,
    front_right_wheel_temp: 30,
    rear_left_wheel_press_bar: 2.5,
    rear_left_wheel_temp: 30,
    rear_right_wheel_press_bar: 2.5,
    rear_right_wheel_temp: 30,
  });
  assert.deepEqual(alertKeys({ tyre_status: tyre(2.19) }), ["tyre"]);
  assert.deepEqual(alertKeys({ tyre_status: tyre(2.2) }), []);
  assert.deepEqual(alertKeys({ tyre_status: tyre(3.4) }), []);
  assert.deepEqual(alertKeys({ tyre_status: tyre(3.41) }), ["tyre"]);
  assert.deepEqual(alertKeys({ tyre_status: tyre(2.5, 75) }), []);
  assert.deepEqual(alertKeys({ tyre_status: tyre(2.5, 76) }), ["tyre"]);
  // 传感器无读数（0）不误报
  assert.deepEqual(alertKeys({ tyre_status: tyre(0, 0) }), []);

  const [alert] = collectVehicleAlerts({
    tyre_status: {
      ...tyre(2.5),
      front_left_wheel_press_bar: 1.9,
      rear_right_wheel_temp: 82,
    },
  }, DEFAULT_VEHICLE_ALERT_CONFIG);
  assert.match(alert.body, /左前 1\.9 bar/);
  assert.match(alert.body, /右后 82°C/);
});

test("cooldown suppresses repeats but re-notifies after expiry or reactivation", () => {
  const config: VehicleAlertConfig = { ...DEFAULT_VEHICLE_ALERT_CONFIG, lowSoc: 50, cooldownMs: 1_000 };
  const low = payload({ soc_status: { soc: 10, charge_state: 0 } });
  const ok = payload({ soc_status: { soc: 80, charge_state: 0 } });

  assert.equal(dispatchVehicleAlerts(low, { now: 10_000, dataDir, config }).length, 1);
  assert.equal(dispatchVehicleAlerts(low, { now: 10_500, dataDir, config }).length, 0);
  assert.equal(dispatchVehicleAlerts(low, { now: 11_000, dataDir, config }).length, 1);
  // 条件消失后重新出现，立即再次提醒
  assert.equal(dispatchVehicleAlerts(ok, { now: 11_100, dataDir, config }).length, 0);
  assert.equal(dispatchVehicleAlerts(low, { now: 11_200, dataDir, config }).length, 1);
});

test("dispatch persists state and delivers only due alerts to the handler", () => {
  const config: VehicleAlertConfig = { ...DEFAULT_VEHICLE_ALERT_CONFIG, lowSoc: 20, cooldownMs: 60_000 };
  const received: VehicleAlert[][] = [];
  setVehicleAlertHandler((alerts) => received.push(alerts));
  const low = payload({ soc_status: { soc: 10, charge_state: 0 } });

  const first = dispatchVehicleAlerts(low, { now: 1_000, dataDir, config });
  dispatchVehicleAlerts(low, { now: 2_000, dataDir, config });
  dispatchVehicleAlerts(low, { now: 61_000, dataDir, config });

  assert.equal(received.length, 2);
  assert.deepEqual(first.map((alert) => alert.key), ["low_battery"]);
  assert.deepEqual(received[1].map((alert) => alert.key), ["low_battery"]);
  const state = JSON.parse(fs.readFileSync(path.join(dataDir, "vehicle-alerts.json"), "utf8"));
  assert.equal(state.active.low_battery, true);
  assert.equal(state.notifiedAt.low_battery, 61_000);
});

test("readVehicleAlertConfig reads env overrides with safe fallbacks", () => {
  assert.deepEqual(readVehicleAlertConfig({}), DEFAULT_VEHICLE_ALERT_CONFIG);
  const parsed = readVehicleAlertConfig({ NIO_ALERT_LOW_SOC: "15", NIO_ALERT_COOLDOWN_MIN: "30" });
  assert.equal(parsed.lowSoc, 15);
  assert.equal(parsed.cooldownMs, 30 * 60_000);
  const invalid = readVehicleAlertConfig({ NIO_ALERT_LOW_SOC: "abc", NIO_ALERT_COOLDOWN_MIN: "0" });
  assert.equal(invalid.lowSoc, DEFAULT_VEHICLE_ALERT_CONFIG.lowSoc);
  assert.equal(invalid.cooldownMs, DEFAULT_VEHICLE_ALERT_CONFIG.cooldownMs);
});
