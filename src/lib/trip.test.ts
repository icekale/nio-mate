import assert from "node:assert/strict";
import test from "node:test";
import type { DriveRecord } from "./timeline";
import { recordedTrips } from "./trip";
import { vehicleStateLabel } from "./vehicle";

test("没有填写蔚来接口时，当日里程和最近行程来自自己的记录", () => {
  const now = new Date(2026, 11, 27, 20).getTime();
  const drive = (hoursAgo: number, distanceKm: number) => ({
    startAt: now - hoursAgo * 3600_000, endAt: now - hoursAgo * 3600_000 + 600_000, distanceKm, durationMin: 10,
    avgSpeedKmh: null, maxSpeedKmh: null, startPlace: "家", startAddress: "某路 1 号", endPlace: null, endAddress: "某路 2 号",
  }) as unknown as DriveRecord;
  const { daily, journey } = recordedTrips([drive(1, 3), drive(12, 17.5), drive(30, 40)], 25_000, now);
  assert.deepEqual([daily?.daily_mileage, daily?.mileage], [20.5, 25_000]);
  assert.equal(journey?.journey?.trip_odometer, 3);
  assert.deepEqual([journey?.journey?.start_location?.poi, journey?.journey?.end_location?.poi], ["家", "某路 2 号"]);
  assert.deepEqual(recordedTrips([], 25_000, now), { daily: null, journey: null });
});

test("停车后蔚来仍返回充电状态、但没有在充电时显示已驻车", () => {
  assert.deepEqual([vehicleStateLabel(3, 0), vehicleStateLabel(3, 1), vehicleStateLabel(3)], ["已驻车", "充电中", "充电中"]);
});

test("安装新软件时显示升级中，换电时仍显示换电中", () => {
  assert.deepEqual([vehicleStateLabel(4, 0, 4), vehicleStateLabel(4, 0, 3), vehicleStateLabel(4, 0, 0), vehicleStateLabel(4)], ["升级中", "升级中", "换电中", "换电中"]);
});
