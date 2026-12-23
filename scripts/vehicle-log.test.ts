import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, before } from "node:test";
import {
  buildDrives,
  buildStates,
  buildSoftwareUpdates,
  listDrives,
  listSoftwareUpdates,
  listVehicleStates,
  readCarSettings,
  readGlobalSettings,
  recordVehicleLog,
  saveCarSettings,
  saveGlobalSettings,
  type VehicleLogPosition,
} from "./vehicle-log.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-vehicle-log-"));
const MIN = 60 * 1000;

before(() => {
  process.env.NIO_DATA_DIR = dir;
});

after(() => {
  delete process.env.NIO_DATA_DIR;
  fs.rmSync(dir, { recursive: true, force: true });
});

function pos(overrides: Partial<VehicleLogPosition>): VehicleLogPosition {
  return {
    profile: "p1", vehicleId: "v1", ts: 0, lat: 31.2, lng: 121.4, soc: 80, rangeKm: 400,
    actualRangeKm: 360, mileage: 1000, vehicleState: 2, chargeState: 0, chargingPowerW: 0,
    insideTemp: 22, outsideTemp: 15, softwareVersion: "2.0.0", ...overrides,
  };
}

test("buildDrives splits on vehicle_state and computes distance/energy", () => {
  const base = new Date(2026, 5, 1, 9, 0, 0).getTime();
  const drives = buildDrives([
    pos({ ts: base, lat: 31.2, lng: 121.4, soc: 80, vehicleState: 2 }),
    pos({ ts: base + 1 * MIN, lat: 31.2, lng: 121.4, soc: 80, vehicleState: 1 }),
    pos({ ts: base + 11 * MIN, lat: 31.21, lng: 121.41, soc: 75, vehicleState: 1 }),
    pos({ ts: base + 21 * MIN, lat: 31.22, lng: 121.42, soc: 70, vehicleState: 1 }),
    pos({ ts: base + 22 * MIN, lat: 31.22, lng: 121.42, soc: 70, vehicleState: 2 }),
  ]);
  assert.equal(drives.length, 1);
  const drive = drives[0];
  assert.equal(drive.vehicleId, "v1");
  assert.ok(drive.distanceKm > 2);
  assert.equal(drive.startSoc, 80);
  assert.equal(drive.endSoc, 70);
  assert.ok(drive.energyKwh !== null && drive.energyKwh > 0);
  assert.equal(drive.durationMin, 20);
  assert.ok(drive.maxSpeedKmh !== null && drive.maxSpeedKmh > 0);
});

test("buildDrives ignores parked-only samples", () => {
  const base = new Date(2026, 5, 1, 9, 0, 0).getTime();
  assert.equal(buildDrives([
    pos({ ts: base, vehicleState: 2 }),
    pos({ ts: base + 10 * MIN, vehicleState: 2 }),
  ]).length, 0);
});

test("buildStates groups consecutive state changes", () => {
  const base = new Date(2026, 5, 1, 9, 0, 0).getTime();
  const states = buildStates([
    pos({ ts: base, vehicleState: 2, chargeState: 0 }),
    pos({ ts: base + 10 * MIN, vehicleState: 1, chargeState: 0 }),
    pos({ ts: base + 20 * MIN, vehicleState: 3, chargeState: 1 }),
    pos({ ts: base + 30 * MIN, vehicleState: 3, chargeState: 1 }),
  ]);
  assert.deepEqual(states.map((s) => s.state), ["parked", "driving", "charging"]);
  assert.equal(states[0].endAt, base + 10 * MIN);
  assert.equal(states[1].endAt, base + 20 * MIN);
  assert.equal(states[2].endAt, base + 30 * MIN);
});

test("buildSoftwareUpdates records version changes only", () => {
  const base = new Date(2026, 5, 1, 9, 0, 0).getTime();
  const updates = buildSoftwareUpdates([
    pos({ ts: base, softwareVersion: "2.0.0" }),
    pos({ ts: base + 10 * MIN, softwareVersion: "2.0.0" }),
    pos({ ts: base + 20 * MIN, softwareVersion: "2.1.0" }),
  ]);
  assert.equal(updates.length, 2);
  assert.deepEqual(updates.map((u) => u.version), ["2.0.0", "2.1.0"]);
  assert.equal(updates[0].endAt, base + 20 * MIN);
});

test("recordVehicleLog persists derived drives, states and updates", () => {
  const base = new Date(2026, 5, 2, 9, 0, 0).getTime();
  recordVehicleLog(pos({ ts: base, vehicleState: 2 }));
  recordVehicleLog(pos({ ts: base + 10 * MIN, lat: 31.21, lng: 121.41, soc: 78, vehicleState: 1 }));
  recordVehicleLog(pos({ ts: base + 20 * MIN, lat: 31.22, lng: 121.42, soc: 75, vehicleState: 1 }));
  recordVehicleLog(pos({ ts: base + 30 * MIN, lat: 31.22, lng: 121.42, soc: 75, vehicleState: 2 }));

  const drives = listDrives("p1", "v1");
  assert.equal(drives.length, 1);
  assert.equal(drives[0].startSoc, 78);
  assert.equal(drives[0].endSoc, 75);

  const states = listVehicleStates("p1", "v1");
  assert.ok(states.some((s) => s.state === "driving"));
  assert.ok(states.every((s) => s.profile === "p1" && s.vehicleId === "v1"));

  const updates = listSoftwareUpdates("p1", "v1");
  assert.equal(updates.length, 1);
});

test("car and global settings round-trip", () => {
  assert.equal(readCarSettings("p1", "v1").usableKwh, null);
  const savedCar = saveCarSettings("p1", "v1", { usableKwh: 100, lfpBattery: true, preferredRange: "ideal" });
  assert.equal(savedCar.usableKwh, 100);
  assert.equal(savedCar.lfpBattery, true);
  assert.equal(savedCar.preferredRange, "ideal");
  assert.equal(readCarSettings("p1", "v1").usableKwh, 100);

  assert.equal(readGlobalSettings().unitOfLength, "km");
  const savedGlobal = saveGlobalSettings({ unitOfLength: "mi", themeMode: "dark", language: "en" });
  assert.equal(savedGlobal.unitOfLength, "mi");
  assert.equal(savedGlobal.themeMode, "dark");
  assert.equal(savedGlobal.language, "en");
  assert.equal(readGlobalSettings().unitOfLength, "mi");
});
