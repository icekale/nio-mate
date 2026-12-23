import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test, { after, before } from "node:test";
import {
  analyticsSummary,
  pruneVehicleSnapshots,
  recordVehicleSnapshot,
} from "./analytics-store.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-retention-"));
const DAY = 24 * 60 * 60 * 1000;

before(() => {
  process.env.NIO_DATA_DIR = dir;
});

after(() => {
  delete process.env.NIO_DATA_DIR;
  fs.rmSync(dir, { recursive: true, force: true });
});

test("pruneVehicleSnapshots keeps 7 days raw, dedupes 7-90 days, aggregates older rows", () => {
  const now = new Date(2026, 5, 15, 12, 0, 0, 0).getTime();
  const dayAt = (daysAgo: number, hour: number) => {
    const d = new Date(now);
    d.setDate(d.getDate() - daysAgo);
    d.setHours(hour, 0, 0, 0);
    return d.getTime();
  };

  // 最近 7 天：保留全部采样
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: dayAt(1, 9), soc: 80, range: 400, mileage: 1000 });
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: dayAt(1, 10), soc: 78, range: 390, mileage: 1005 });
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: dayAt(2, 9), soc: 70, range: 350, mileage: 990 });

  // 7–90 天：同一天多条只保留最新一条
  const midTs1 = dayAt(10, 9);
  const midTs2 = dayAt(10, 11);
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: midTs1, soc: 65, range: 320, mileage: 1100 });
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: midTs2, soc: 60, range: 300, mileage: 1120 });
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: dayAt(20, 9), soc: 50, range: 250, mileage: 1200 });

  // 超过 90 天：聚合成每日汇总后删除原始行
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: dayAt(100, 9), soc: 80, range: 400, mileage: 1000 });
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v1", ts: dayAt(100, 10), soc: 60, range: 380, mileage: 1010 });
  recordVehicleSnapshot({ profile: "p1", vehicleId: "v2", ts: dayAt(100, 9), soc: 40, range: 200, mileage: 500 });

  const result = pruneVehicleSnapshots(now);
  assert.equal(result.aggregatedDays, 2);
  assert.equal(result.removedOldRows, 3);
  assert.equal(result.dedupedRows, 1);

  // 保留最近 7 天 3 条 + 7–90 天去重后 2 条
  const summary = analyticsSummary("p1");
  assert.equal(summary.snapshots, 5);
  assert.equal(summary.latestSnapshotAt, dayAt(1, 10));

  const db = new DatabaseSync(path.join(dir, "nio-dash.db"));
  try {
    const rows = db.prepare(`SELECT profile, vehicle_id, day, samples, soc_min, soc_max, soc_avg,
      range_min, range_max, mileage_max FROM vehicle_daily ORDER BY vehicle_id`).all() as Array<Record<string, unknown>>;
    assert.equal(rows.length, 2);
    const v1 = rows.find((row) => row.vehicle_id === "v1");
    assert.ok(v1);
    assert.equal(v1.profile, "p1");
    assert.equal(v1.samples, 2);
    assert.equal(v1.soc_min, 60);
    assert.equal(v1.soc_max, 80);
    assert.equal(v1.soc_avg, 70);
    assert.equal(v1.range_min, 380);
    assert.equal(v1.range_max, 400);
    assert.equal(v1.mileage_max, 1010);
    const v2 = rows.find((row) => row.vehicle_id === "v2");
    assert.ok(v2);
    assert.equal(v2.samples, 1);
    assert.equal(v2.soc_avg, 40);

    const leftovers = db.prepare(`SELECT COUNT(*) AS n FROM vehicle_snapshots WHERE sampled_at < ?`)
      .get(now - 90 * DAY) as { n: number };
    assert.equal(leftovers.n, 0);

    const keptMid = db.prepare(`SELECT sampled_at FROM vehicle_snapshots WHERE sampled_at < ? ORDER BY sampled_at`)
      .all(now - 7 * DAY) as Array<{ sampled_at: number }>;
    assert.deepEqual(keptMid.map((row) => row.sampled_at), [dayAt(20, 9), midTs2]);
  } finally {
    db.close();
  }

  // 重复执行应保持幂等
  const again = pruneVehicleSnapshots(now);
  assert.deepEqual(again, { aggregatedDays: 0, dedupedRows: 0, removedOldRows: 0 });
  assert.equal(analyticsSummary("p1").snapshots, 5);
});
