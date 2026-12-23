import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { buildTrayDashboard } from "./tray-panel.js";
import { trayFmtDuration, trayRelativeTime, trayUntil } from "../src/lib/tray-panel.js";

let dir: string;

before(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-tray-panel-"));
  process.env.NIO_DATA_DIR = dir;
  fs.writeFileSync(path.join(dir, "config.env"), [
    "NIO_VEHICLE_POLL_DAY_SEC=1800",
    "NIO_VEHICLE_POLL_NIGHT_SEC=3600",
    "NIO_VEHICLE_POLL_DRIVING_SEC=900",
    "NIO_CHANGE_POLL_INTERVAL=86400",
  ].join("\n"));
});

after(() => {
  delete process.env.NIO_DATA_DIR;
  fs.rmSync(dir, { recursive: true, force: true });
});

test("empty data dir yields safe defaults and scheduled poll info", () => {
  const board = buildTrayDashboard({ dataDir: dir, envFile: path.join(dir, "config.env"), now: new Date(2026, 5, 1, 12, 0).getTime() });
  assert.equal(board.ok, true);
  assert.equal(board.account.loggedIn, false);
  assert.equal(board.vehicle.soc, null);
  assert.equal(board.vehicle.locked, null);
  assert.equal(board.checkin.checkedIn, false);
  assert.equal(board.checkin.claimable, 0);
  assert.equal(board.poll.vehicleReason, "day");
  assert.equal(board.poll.vehicleIntervalSec, 1800);
  assert.equal(board.poll.changeIntervalSec, 86400);
  assert.deepEqual(board.logs, []);
});

test("aggregates vehicle, today's checkin and welfare rewards", () => {
  const now = new Date(2026, 5, 1, 14, 0).getTime();
  fs.writeFileSync(path.join(dir, "vehicle.json"), JSON.stringify({
    data: { status: {
      soc_status: { soc: 52, remaining_range: 276, remaining_actual_range: 240, charge_state: 0, charging_power: 0 },
      exterior_status: { vehicle_state: 2, mileage: 15871 },
      hvac_status: { temperature: 24, outside_temperature: 31 },
      door_status: { vehicle_lock_status: 1, door_ajar_front_left_status: 1, tailgate_ajar_status: 0 },
    } },
  }));
  fs.writeFileSync(path.join(dir, "last-fetch.json"), JSON.stringify({ ok: true, at: now - 600_000, error: null }));
  fs.writeFileSync(path.join(dir, "checkin.json"), JSON.stringify({ checked_in: true, continuous_days: 7, run_day: "2026-06-01" }));
  fs.writeFileSync(path.join(dir, "welfare.json"), JSON.stringify({ snapshot: {
    ok: true, at: now - 60_000, error: null,
    checkin: { checkedIn: true, canCompensate: false, continuousDays: 7, accumulateDays: 30, credit: 120, tip: null },
    calendar: [],
    tasks: [],
    claimable: [{ id: "a" }, { id: "b" }],
    boxes: [{ planId: "p1" }],
    center: { credit: 1024, medals: [], communities: [], tasks: [{ id: "t1", title: "任务", award: "5", state: "claimable" }, { id: "t2", title: "任务2", award: "5", state: "claimed" }] },
    auto: {},
  } }));

  const board = buildTrayDashboard({ dataDir: dir, envFile: path.join(dir, "config.env"), now });
  assert.equal(board.vehicle.soc, 52);
  assert.equal(board.vehicle.range, 276);
  assert.equal(board.vehicle.actualRange, 240);
  assert.equal(board.vehicle.vehicleState, 2);
  assert.equal(board.vehicle.chargeState, 0);
  assert.equal(board.vehicle.mileage, 15871);
  assert.equal(board.vehicle.insideTemp, 24);
  assert.equal(board.vehicle.outsideTemp, 31);
  assert.equal(board.vehicle.locked, true);
  assert.equal(board.vehicle.openDoors, 1);
  assert.equal(board.vehicle.ok, true);
  assert.equal(board.vehicle.at, now - 600_000);
  assert.equal(board.checkin.checkedIn, true);
  assert.equal(board.checkin.continuousDays, 7);
  assert.equal(board.checkin.credit, 1024);
  assert.equal(board.checkin.claimable, 3);
  assert.equal(board.checkin.boxes, 1);
});

test("stale checkin record from another day is not treated as today's", () => {
  fs.writeFileSync(path.join(dir, "checkin.json"), JSON.stringify({ checked_in: true, continuous_days: 7, run_day: "2020-01-01" }));
  fs.rmSync(path.join(dir, "welfare.json"), { force: true });
  const board = buildTrayDashboard({ dataDir: dir, envFile: path.join(dir, "config.env"), now: new Date(2026, 5, 1, 14, 0).getTime() });
  assert.equal(board.checkin.checkedIn, false);
  assert.equal(board.checkin.continuousDays, 0);
  assert.equal(board.checkin.claimable, 0);
});

test("tray time helpers format boundaries", () => {
  assert.equal(trayFmtDuration(1800), "30 分钟");
  assert.equal(trayFmtDuration(86400), "24 小时");
  assert.equal(trayFmtDuration(45), "45 秒");
  assert.equal(trayFmtDuration(null), "—");
  const now = 1_000_000_000;
  assert.equal(trayRelativeTime(now - 10_000, now), "刚刚");
  assert.equal(trayRelativeTime(now - 300_000, now), "5 分钟前");
  assert.equal(trayRelativeTime(now - 7_200_000, now), "2 小时前");
  assert.equal(trayRelativeTime(null, now), "—");
  assert.equal(trayUntil(now + 2_000, now), "即将");
  assert.equal(trayUntil(now + 120_000, now), "2 分钟后");
  assert.equal(trayUntil(now + 7_200_000, now), "2 小时后");
  assert.equal(trayUntil(null, now), "—");
});
