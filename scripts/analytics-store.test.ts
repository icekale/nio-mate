import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  analyticsSummary,
  readCheckinHistory,
  readRecentOrders,
  recordCheckinHistory,
  recordNotificationToDb,
  recordOrdersToDb,
  recordVehicleSnapshot,
} from "./analytics-store.js";

let dir: string;

before(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-analytics-"));
  process.env.NIO_DATA_DIR = dir;
});

after(() => {
  delete process.env.NIO_DATA_DIR;
  fs.rmSync(dir, { recursive: true, force: true });
});

test("analytics store mirrors check-in history, orders, snapshots and notifications", () => {
  recordCheckinHistory({ profile: "p1", day: "2026-03-01", checkedIn: true, continuousDays: 3, source: "checkin_submit", at: 1 });
  recordCheckinHistory({ profile: "p1", day: "2026-03-02", checkedIn: false, continuousDays: 0, source: "checkin_api", at: 2 });
  // 同一天再次写入应覆盖而不是新增
  recordCheckinHistory({ profile: "p1", day: "2026-03-02", checkedIn: true, continuousDays: 4, source: "checkin_submit", at: 3 });

  const history = readCheckinHistory("p1");
  assert.deepEqual(history.map((row) => [row.day, row.checkedIn, row.continuousDays]), [
    ["2026-03-01", true, 3],
    ["2026-03-02", true, 4],
  ]);
  assert.deepEqual(readCheckinHistory("other"), []);

  recordOrdersToDb([
    { orderNo: "A1", createTime: 100 },
    { orderNo: "A2", createTime: 200 },
  ], "p1");
  assert.deepEqual(readRecentOrders("p1").map((order) => order.orderNo), ["A2", "A1"]);

  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: 1000, soc: 80, range: 400, mileage: 12345 });
  recordNotificationToDb("checkin", "签到成功", "连续 4 天");

  const summary = analyticsSummary("p1");
  assert.equal(summary.checkinDays, 2);
  assert.equal(summary.checkedInDays, 2);
  assert.equal(summary.lastCheckinDay, "2026-03-02");
  assert.equal(summary.orders, 2);
  assert.equal(summary.snapshots, 1);
  assert.equal(summary.notifications, 1);
  assert.equal(summary.latestSnapshotAt, 1000);
  assert.ok(fs.existsSync(path.join(dir, "nio-mate.db")));
});
