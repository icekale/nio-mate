import assert from "node:assert/strict";
import test from "node:test";
import { buildDailyPaths, journeySnapshots } from "./path-history";
import type { VehicleSnapshot } from "./vehicle";

const noon = new Date(2027, 0, 2, 12).getTime(), minute = 60_000;
/** 第几分钟在哪里；每 0.01 度约 1.1 km */
const at = (minutes: number, north: number, vehicleState?: number): VehicleSnapshot =>
  ({ ts: noon + minutes * minute, lat: 36 + north, lng: 117, soc: 50, range: 0, actualRange: 0, mileage: 0, insideTemp: 0, outsideTemp: 0, ...(vehicleState !== undefined && { vehicleState }) });

test("中间停过就分成两段，第几段连着数", () => {
  const [day] = buildDailyPaths([
    at(0, 0, 2), at(1, 0, 1), at(3, 0.02, 1), at(5, 0.02, 2),
    // 只采到一个点的画不出路线，不算一段，也不占号
    at(20, 0.03, 1), at(22, 0.03, 2),
    at(40, 0.03, 1), at(43, 0.05, 1), at(46, 0.06, 1), at(50, 0.06, 2),
  ]);
  assert.deepEqual(day.trips.map(trip => [trip.index, trip.points.length]), [[1, 2], [2, 3]]);
  assert.equal(day.day, "2027-01-02");
  assert.ok(Math.abs(day.distanceKm - 0.05 * 111.195) < 0.01, String(day.distanceKm));
  assert.deepEqual([day.trips[1].startTime, day.trips[1].endTime], [noon + 40 * minute, noon + 46 * minute]);
});

test("定位飘动和没有定位的采样不算路线", () => {
  const [day] = buildDailyPaths([at(0, 0, 1), at(1, 0.0001, 1), { ...at(2, 0, 1), lat: 0, lng: 0 }, at(3, 0.02, 1)]);
  assert.deepEqual(day.trips.map(trip => trip.points.length), [2]);
});

test("很早的采样没有行驶状态，从移动推算", () => {
  const [day] = buildDailyPaths([at(0, 0), at(5, 0.01), at(10, 0.02), at(15, 0.02), at(70, 0.02), at(75, 0.04)]);
  assert.deepEqual(day.trips.map(trip => [trip.index, trip.points.length]), [[1, 3], [2, 2]]);
});

test("每天一份，新的在前；蔚来的两段行程不连成一段", () => {
  const trip = (start: number, lat: number) => ({ trip_id: String(start), start_time: noon + start * minute, end_time: noon + (start + 10) * minute, start: { lat, lng: 117 }, end: { lat: lat + 0.05, lng: 117 } });
  const days = buildDailyPaths([...journeySnapshots([trip(0, 36), trip(11, 36.05)]), at(-1440, 0, 1), at(-1438, 0.02, 1)]);
  assert.deepEqual(days.map(({ day, trips }) => [day, trips.length]), [["2027-01-02", 2], ["2027-01-01", 1]]);
});
